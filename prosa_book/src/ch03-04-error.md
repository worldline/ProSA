# Error

When making production grade application, error handling is really important.
It is out of the question for the application to crash on an unhandled error.
And even in such occurrence, it is mandatory to have logs about the root cause of such crash.

If there is one piece of advice we learned implementing ProSA, it is to avoid using any method that can result in a panic (such as `.unwrap()`) and prefer handling every error correctly.
Errors should be forwarded to the caller, transformed into another error type using the `From` trait or handled properly when encountered.

```rust,ignore
use thiserror::Error;
use prosa::core::service::ServiceError;

#[derive(Debug, Error)]
/// ProSA specific processor error
pub enum ProcSpecificError {
    /// IO error
    #[error("Proc IO error `{0}`")]
    Io(#[from] std::io::Error),
    /// Other error
    #[error("Proc other error `{0}`")]
    Other(String),
}

impl From<ProcSpecificError> for ServiceError {
    fn from(e: ProcSpecificError) -> Self {
        match e {
            ProcSpecificError::Io(io_error) => {
                ServiceError::UnableToReachService(io_error.to_string())
            }
            ProcSpecificError::Other(error) => ServiceError::UnableToReachService(error),
        }
    }
}

impl ProcError for ProcSpecificError {
    fn recoverable(&self) -> bool {
        match self {
            ProcSpecificError::Io(_error) => false,
            ProcSpecificError::Other(_error) => false,
        }
    }
}
```

## Service Error

When you deal with ProSA internal transaction, you need to pay attention to [ServiceError](https://docs.rs/prosa/latest/prosa/core/service/enum.ServiceError.html).
This type is the base error type that a SOA[^soa] need to handle.
In it, you'll find:
- `UnableToReachService` indicate that the service is not available. You should stop sending transaction to it, and send service test until it's available.
- `Timeout` is an error about your processing time. To guarantee real-time processing, you need to propagate this information to indicate the source that you were not able to process the transaction in time.
- `ProtocolError` indicate a protocol issue on the source request. In that case you need to check your API version.

## Processor error

As you can see when you implement a processor, [internal_run](https://docs.rs/prosa/latest/prosa/core/proc/trait.Proc.html#tymethod.internal_run) method return a ProcError.

This error follow the same principle as the [std::error::Error](https://doc.rust-lang.org/std/error/trait.Error.html).
It's a trait that you need to implement to be usable for your processor.

By default, it already implements some of the default error types.

But when you implement your processor, a good practice is to define your own specific error with [thiserror](https://docs.rs/thiserror/latest/thiserror/).
Following that, you can implement the [prosa::core::error::ProcError](https://docs.rs/prosa/latest/prosa/core/error/trait.ProcError.html) trait.

## Processor restart

Processors have an internal feature to automatically restart if the ProcError is recoverable.
It means that the error is transient and the processor can be restarted.

Before restarting, the processor waits for the current restart delay plus the error's `recovery_duration()`.
The restart delay starts at `proc_restart_duration_period` (see [Processor settings](ch03-01-settings.md)) and increases on every new error, roughly doubling, until it reaches `proc_max_restart_period`.
The delay is kept for the whole life of the processor: it is not reset after a successful restart.

A restart calls `internal_run` again on the same processor object, so it registers again with `add_proc` like on its first start.

## Panics

Each processor runs on its own thread and Tokio runtime (or as its own task on the main runtime when configured with 0 threads), so a panic stops only the processor where it happens. The rest of ProSA keeps running.

A panicking processor is not restarted: only errors returned as a `ProcError` trigger the restart mechanism.
The main task is not notified either. The processor stays in the service table until the main task fails to send it a service table or configuration update, and requests sent to its services fail in the meantime.
The panic message is only written to the standard error output, not to the ProSA logs or traces.

A panic in a task spawned by your processor is only detected if you await its `JoinHandle`: you then get a `tokio::task::JoinError`, which is not recoverable.
If you drop the handle, the panic goes unnoticed and the processor keeps running without that task.

This is why you should avoid methods that can panic, such as `.unwrap()`, on runtime paths, and return errors instead.

If you set `panic = "abort"` in your release profile, any panic stops the whole process.

[^soa]: Service Oriented Architecture. There is a lot of good reading about microservice resilience that is useful when you want to implement a service properly.
