# Service

This part provides all the information you need to work with services within ProSA.

## Listening to a service

### Single

When your processor starts, you register it with the main task using [`add_proc()`](https://docs.rs/prosa/latest/prosa/core/proc/struct.ProcParam.html#method.add_proc).
After declaration, the main task gains access to a queue for sending service requests to your processor.
However, by default, your processor doesn't listen to any services.
To start listening to a specific service, call [`add_service_proc()`](https://docs.rs/prosa/latest/prosa/core/proc/struct.ProcParam.html#method.add_service_proc)

```rust,ignore
# #[proc]
# struct MyProc {}
#
# #[proc]
# impl<A> Proc<A> for MyProc
# where
#     A: Adaptor + std::marker::Send + std::marker::Sync,
# {
    async fn internal_run(&mut self) -> Result<(), Box<dyn ProcError + Send + Sync>> {
        // Declare the processor
        self.proc.add_proc().await?;

        // Add all service to listen to
        self.proc
            .add_service_proc(vec![String::from("SERVICE_NAME")])
            .await?;

        loop {
            if let Some(msg) = self.internal_rx_queue.recv().await {
                match msg {
                    InternalMsg::Request(msg) => {
                        // Handle request from a declared service
                    }
                    InternalMsg::Response(msg) => {
                        // Handle response to a request sent with this queue as response queue
                    },
                    InternalMsg::Error(err) => {
                        // Handle errors as if they were responses
                    },
                    InternalMsg::Config(_config) => {
                        // Reload the settings, see the processor creation chapter
                    },
                    InternalMsg::Service(table) => self.service = table,
                    InternalMsg::Shutdown => {
                        self.proc.remove_proc(None).await?;
                        return Ok(());
                    }
                }
            }
        }
    }
# }
```

### Multiple

When designing more complex processors, you may need to handle multiple subtasks, each requiring interactions with ProSA services.

In this case, you can declare multiple listener subtasks, each of which subscribes individually to its relevant service(s).

```rust,ignore
# #[proc]
# struct MyProc {}
#
# #[proc]
# impl<A> Proc<A> for MyProc
# where
#     A: Adaptor + std::marker::Send + std::marker::Sync,
# {
    async fn internal_run(&mut self) -> Result<(), Box<dyn ProcError + Send + Sync>> {
        // Declare the processor
        self.proc.add_proc().await?;

        // Create a bus queue for subtask communication
        let (tx_queue, mut rx_queue) = tokio::sync::mpsc::channel(2048);
        let sub_proc = self.proc.clone();
        let subtask_id = 1;

        let subtask = tokio::spawn(async move {
            // Register the subtask queue with the main task
            sub_proc.add_proc_queue(tx_queue, subtask_id).await?;

            // Register a service for this subtask only
            sub_proc.add_service(vec![String::from("SERVICE_NAME")], subtask_id).await?;
            // Call `sub_proc.remove_service()` with the same arguments if the service is no longer available

            // Local service table for the task
            let mut service: Arc<ServiceTable<M>> = Default::default();
            loop {
                if let Some(msg) = rx_queue.recv().await {
                    match msg {
                        InternalMsg::Request(msg) => {
                            // Handle request for this subtask
                        }
                        InternalMsg::Response(msg) => {
                            // Handle response to a request sent with this subtask queue as response queue
                        },
                        InternalMsg::Error(err) => {
                            // Handle errors as if they were responses
                        },
                        InternalMsg::Config(_config) => {
                            // Reload the settings, see the processor creation chapter
                        },
                        InternalMsg::Service(table) => service = table,
                        InternalMsg::Shutdown => {
                            // Remove the subtask queue and its services
                            sub_proc.remove_proc_queue(subtask_id).await?;
                            return Ok::<(), BusError>(());
                        }
                    }
                }
            }
        });

        loop {
            if let Some(msg) = self.internal_rx_queue.recv().await {
                match msg {
                    InternalMsg::Request(msg) => {
                        // Handle request from a declared service
                    }
                    InternalMsg::Response(msg) => {
                        // Handle response to a request sent with this queue as response queue
                    },
                    InternalMsg::Error(err) => {
                        // Handle errors as if they were responses
                    },
                    InternalMsg::Config(_config) => {
                        // Reload the settings, see the processor creation chapter
                    },
                    InternalMsg::Service(table) => self.service = table,
                    InternalMsg::Shutdown => {
                        // Wait for the subtask to process its own shutdown message
                        subtask.await??;
                        self.proc.remove_proc(None).await?;
                        return Ok(());
                    }
                }
            }
        }
    }
# }
```

## Sending messages

### Single

Even if your processor only sends messages, register it using [`add_proc()`](https://docs.rs/prosa/latest/prosa/core/proc/struct.ProcParam.html#method.add_proc): the main task then sends it the service table and its configuration.
Responses and errors for your requests are sent to the response queue given to [`RequestMsg::new()`](https://docs.rs/prosa/latest/prosa/core/msg/struct.RequestMsg.html#method.new), here the processor queue from [`get_service_queue()`](https://docs.rs/prosa/latest/prosa/core/proc/struct.ProcParam.html#method.get_service_queue).
After that, you are free to call any services.

```rust,ignore
# #[proc]
# struct MyProc {}
#
# #[proc]
# impl<A> Proc<A> for MyProc
# where
#     A: Adaptor + std::marker::Send + std::marker::Sync,
# {
    async fn internal_run(&mut self) -> Result<(), Box<dyn ProcError + Send + Sync>> {
        // Register the processor
        self.proc.add_proc().await?;

        // Wait for the service table before sending messages to a service
        loop {
            if let Some(msg) = self.internal_rx_queue.recv().await {
                match msg {
                    InternalMsg::Request(msg) => {
                        // Handle incoming requests if needed
                    }
                    InternalMsg::Response(msg) => {
                        // Handle response
                    },
                    InternalMsg::Error(err) => {
                        // Handle errors
                    },
                    InternalMsg::Config(_config) => {
                        // Reload the settings, see the processor creation chapter
                    },
                    InternalMsg::Service(table) => self.service = table,
                    InternalMsg::Shutdown => {
                        self.proc.remove_proc(None).await?;
                        return Ok(());
                    }
                }
            }

            // Attempt to send a message if the service is available
            if let Some(service) = self.service.get_proc_service("SERVICE_NAME") {
                let trans = RequestMsg::new(
                    String::from("SERVICE_NAME"),
                    M::default(),
                    self.proc.get_service_queue()
                );
                service.proc_queue.send(InternalMsg::Request(trans)).await?;
            }
        }
    }
# }
```

### Multiple

If you have multiple subtasks, each must use its own queue to ensure responses are routed to the correct subtask.
The logic is similar to single senders, but you specify the queue when sending messages.
`internal_run()` must keep running while its subtasks work: when it returns, the processor is removed and its runtime stops.

```rust,ignore
# #[proc]
# struct MyProc {}
#
# #[proc]
# impl<A> Proc<A> for MyProc
# where
#     A: Adaptor + std::marker::Send + std::marker::Sync,
# {
    async fn internal_run(&mut self) -> Result<(), Box<dyn ProcError + Send + Sync>> {
        // Create a queue for subtask communication
        let (tx_queue, mut rx_queue) = tokio::sync::mpsc::channel(2048);
        let sub_proc = self.proc.clone();
        let subtask_id = 1;

        let subtask = tokio::spawn(async move {
            // Register the subtask queue to the main task
            sub_proc.add_proc_queue(tx_queue.clone(), subtask_id).await?;

            // Local service table for the subtask
            let mut service: Arc<ServiceTable<M>> = Default::default();
            loop {
                if let Some(msg) = rx_queue.recv().await {
                    match msg {
                        InternalMsg::Request(msg) => {
                            // No service is registered for this subtask
                        },
                        InternalMsg::Response(msg) => {
                            // Handle response for this subtask
                        },
                        InternalMsg::Error(err) => {
                            // Handle errors for this subtask
                        },
                        InternalMsg::Config(_config) => {
                            // Reload the settings, see the processor creation chapter
                        },
                        InternalMsg::Service(table) => service = table,
                        InternalMsg::Shutdown => {
                            sub_proc.remove_proc_queue(subtask_id).await?;
                            return Ok::<(), Box<dyn ProcError + Send + Sync>>(());
                        }
                    }
                }

                // Attempt to send a message if the service is available
                if let Some(service) = service.get_proc_service("SERVICE_NAME") {
                    let trans = RequestMsg::new(
                        String::from("SERVICE_NAME"),
                        M::default(),
                        tx_queue.clone(),
                    );
                    service.proc_queue.send(InternalMsg::Request(trans)).await?;
                }
            }
        });

        // Keep the processor running until the subtask ends
        subtask.await?
    }
# }
```
