# Observability

As discussed in the [Configuration](ch01-02-01-observability.md) chapter, ProSA uses the [Opentelemetry](https://opentelemetry.io/docs/languages/rust/) stack to provide metrics, traces and logs.
All required settings are described in this chapter.

This section explains how you can use observability features for your own purposes.
When you create an adaptor, you may want to generate custom metrics, traces or logs from relevant data you are processing.

It is important to understand how to implement these features within ProSA, as ProSA handles much of the integration for you.

ProSA re-exports the OpenTelemetry API as `prosa::otel` and `tracing` as `prosa::tracing`, so you don't need to add OpenTelemetry or `tracing` dependencies:
```rust,ignore
use prosa::otel::{KeyValue, metrics};
use prosa::tracing::{debug, error, info, trace, warn};
```

## Metrics

Metrics in ProSA are managed using the [OpenTelemetry Meter](https://docs.rs/opentelemetry/latest/opentelemetry/metrics/struct.Meter.html).
With the meter, you can declare counters, gauges, and more.

A meter is created from the [main task](https://docs.rs/prosa/latest/prosa/core/main/struct.Main.html#method.meter) or from [processors](https://docs.rs/prosa/latest/prosa/core/proc/struct.ProcParam.html#method.meter).
You create your metrics using this meter object.

```rust,ignore
# use prosa::core::msg::Tvf;
# use prosa::otel::KeyValue;
#
fn create_metrics<M>(proc_param: prosa::core::proc::ProcParam<M>)
where
  M: Sized + Clone + std::fmt::Debug + Tvf + Default + 'static + Send + Sync,
{
  // Get a meter to create your metrics
  let meter = proc_param.meter("prosa_metric_name");

  // Create a gauge for your metric
  let gauge_meter = meter
    .u64_gauge("prosa_gauge_metric_name")
    .with_description("Custom ProSA gauge metric")
    .build();

  // Record your value for the gauge with custom keys
  gauge_meter.record(
    42u64,
    &[
        KeyValue::new("prosa_name", "MyAwesomeProSA"),
        KeyValue::new("type", "custom"),
    ],
  );
}
```

If you want to create asynchronous metrics with regular updates, for example triggered by messages, you can do:
```rust,ignore
# use prosa::core::msg::Tvf;
# use prosa::otel::KeyValue;
#
fn create_async_metrics<M>(proc_param: prosa::core::proc::ProcParam<M>) -> tokio::sync::watch::Sender<u64>
where
  M: Sized + Clone + std::fmt::Debug + Tvf + Default + 'static + Send + Sync,
{
  // Get a meter to create your metrics
  let meter = proc_param.meter("prosa_async_metric_name");

  let (value, watch_value) = tokio::sync::watch::channel(0u64);
  let _observable_gauge = meter
    .u64_observable_gauge("prosa_gauge_async_metric_name")
    .with_description("Custom ProSA gauge async metric")
    .with_callback(move |observer| {
      let value = *watch_value.borrow();
      observer.observe(
        value,
        &[
          KeyValue::new("prosa_name", "MyAwesomeProSA"),
          KeyValue::new("type", "custom"),
        ],
      );

      // You can call `observe()` multiple times if you have metrics with different labels
    })
    .build();

  value
}

fn push_metric(metric_sender: tokio::sync::watch::Sender<u64>) {
  metric_sender.send(42);
  // Alternatively, use `send_modify()` if you need to modify the value in place
}
```

## Traces

If you package ProSA with cargo-prosa, traces are automatically configured.
If you want to set it up manually in your Observability setting, use the [`tracing_init()`](https://docs.rs/prosa-utils/latest/prosa_utils/config/observability/struct.Observability.html#method.tracing_init) method.

Once tracing is configured, you can use the [Tracing](https://docs.rs/tracing/latest/tracing/) crate anywhere in your code.
Tracing creates spans and sends them automatically to the configured [tracing endpoint](ch01-02-01-observability.html#opentelemetry) or to [stdout](ch01-02-01-observability.html#stdout).

Tracing is also deeply integrated into ProSA's internal [messaging](https://docs.rs/prosa/latest/prosa/core/msg/trait.Msg.html).
ProSA messages (which implement the `prosa::core::msg::Msg` trait) have an internal span that represents the flow of a message through ProSA services.
This span starts when the message is created, and closes when the span of the message is dropped.

```rust,ignore
# use prosa::core::msg::Tvf;
#
fn process_prosa_msg<T, M>(msg: T)
where
  M: Sized + Clone + Tvf,
  T: prosa::core::msg::Msg<M> + std::fmt::Debug,
{
  // Enter the span of the message: events emitted while the guard is alive are attached to it.
  // When the guard is dropped at the end of the function, it exits the span (without closing it).
  let _enter = msg.enter_span();

  prosa::tracing::info!("Add an info with the message to the entered span: {msg:?}");

  let msg_span = msg.get_span();
  // You can also retrieve the span of the message if you want to link it to something else.
}
```

## Logs

With traces, standalone logs are often less useful, since events are better attached to spans, making it easier to know which transaction produced a given log message.

However, if you want to log messages, you can use the [log](https://docs.rs/log/latest/log/) crate.
ProSA doesn't re-export it, so add `log` as a dependency of your project.
Like tracing, logging is provisioned automatically with ProSA: `log` records are forwarded as tracing events.

```rust,ignore
log::info!("Generate an info log");
```

Like any tracing event, these records are attached to the current span, so if you configure traces, your logs are included as part of the traces.
The [`logs` settings](ch01-02-01-observability.md#settings) (OpenTelemetry logs exporter) are only used when no `traces` section is configured.
