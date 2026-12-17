# Processor declaration

In the previous chapter, you learned how to declare your [Adaptor](ch02-03-declaration.md).
Now it's time to declare your processor.

As with the Adaptor, you need to declare your processor using [cargo metadata](https://doc.rust-lang.org/cargo/reference/manifest.html#the-metadata-table).
In your _Cargo.toml_, you should include a section like this:
```toml
[package.metadata.prosa.<processor_name>]
proc = "<path to your processor>"
settings = "<path to your processor's settings>"
adaptor = []
```

Paths are relative to your crate root, without the crate name: cargo-prosa prefixes them with it.

Of course, in this section you can also list adaptors. You may have generic adaptors that cover most cases.

For an example, see [ProSA - Cargo.toml](https://github.com/worldline/ProSA/blob/main/prosa/Cargo.toml#L29-L40).

If you declare this metadata correctly, you will be able to see your processor, settings, and adaptors when using [cargo-prosa](ch01-01-cargo-prosa.md#use).
