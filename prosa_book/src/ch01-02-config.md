# Configuration

ProSA uses a standard YAML (or TOML) file to configure itself, as well as its sub-processors and adaptors.
The ProSA binary watches its configuration files and reloads them when their content changes: the log level is updated and processors are notified of the new configuration.

## Single configuration file

By default, ProSA will look for the configuration file `prosa.yml` in the current directory.
The configuration is structured to include common settings and your desired processors.
Each processor is configured under its name, with `-` replaced by `_` (a processor named `proc-1` uses the `proc_1` key):
```yaml
name: "prosa-name"
observability:
  level: debug
  metrics:
    stdout:
      level: info
  traces:
    stdout:
      level: debug
  logs:
    stdout:
      level: debug

proc_1:
  # Your processor 1 configuration

proc_2:
  # Your processor 2 configuration
```

## Multiple configuration file

You can also spread the configuration of your ProSA processors over multiple files.
Instead of specifying a single file, you can indicate a folder containing all your configuration files.
The folder is read recursively, and its `.yml`, `.yaml` and `.toml` files are loaded in sorted path order.

```yaml
# /etc/myprosa/main.yml

name: "prosa-name"
observability:
  level: debug
  metrics:
    stdout:
      level: info
  traces:
    stdout:
      level: debug
  logs:
    stdout:
      level: debug
```

```yaml
# /etc/myprosa/proc_1.yml

proc_1:
  # Your processor 1 configuration
```

```yaml
# /etc/myprosa/proc_2.yml

proc_2:
  # Your processor 2 configuration
```

## Environment variables

ProSA can also be configured using environment variables, assuming you only have one ProSA instance running on your system.
For example, you can set the ProSA name by filling the variable `PROSA_NAME="prosa-name"`.
