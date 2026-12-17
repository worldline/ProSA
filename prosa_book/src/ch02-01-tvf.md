# TVF

**T**ag **V**alue **F**ormat is the internal message interface used by ProSA.

It's not a full-fledged format but a [Rust trait](https://docs.rs/prosa-utils/latest/prosa_utils/msg/tvf/trait.Tvf.html) that defines what a message format should support.

Currently, only the [SimpleStringTvf](https://docs.rs/prosa-utils/latest/prosa_utils/msg/simple_string_tvf/struct.SimpleStringTvf.html) implementation exists.
However, in the future, others could implement the TVF trait, such as [ProtoBuf](https://docs.rs/protobuf/latest/protobuf/), and more.

## Usage

In ProSA, [`Tvf`](https://docs.rs/prosa-utils/latest/prosa_utils/msg/tvf/trait.Tvf.html) is used as a generic message type that can support various serialization strategies.
The trait allows you to:
- Add fields using `put_*` methods
- Retrieve fields using `get_*` methods
- Access information from the container
- ...

Most of the time, when using a component that uses TVF, you'll see a generic declaration like:
```rust,ignore
# struct StructObject<M> { _phantom: std::marker::PhantomData<M> }
impl<M> StructObject<M>
where
    M: 'static
        + std::marker::Send
        + std::marker::Sync
        + std::marker::Sized
        + std::clone::Clone
        + std::fmt::Debug
        + prosa_utils::msg::tvf::Tvf
        + std::default::Default,
{
    fn create_tvf() -> M {
        let mut buffer = M::default();
        buffer.put_string(1, "value");
        println!("TVF contains: {buffer:?}");
        buffer
    }
}
```

> To create a TVF, the `Default` trait must be implemented.

> Good to have are `Clone` and `Debug` for your TVF. When TVFs are used for messaging, `Send` and `Sync` are essential to safely move them across threads.

## Constructing TVF Messages with the `tvf!` Macro

Instead of manually calling `put_*` methods one by one, you can use the `tvf!` procedural macro to construct TVF messages with a concise syntax.

### Basic usage (map)

Create a TVF with key-value pairs using `=>`:

```rust,ignore
use prosa_macros::tvf;
use prosa_utils::msg::simple_string_tvf::SimpleStringTvf;

let message = tvf!(SimpleStringTvf {
    1 => "hello",
    2 => 42,
    3 => 3.14,
    4 => false,
    5 => true,
});
```

Integer values are inferred as signed (`i64`) by default. A `u8` suffix gives a byte (`u8`), other
unsigned suffixes give an unsigned (`u64`). Boolean values are stored as bytes:
`false` becomes `0u8` and `true` becomes `1u8`. Character and byte literals (`'a'`, `b'a'`) are
stored as bytes, and byte-string literals (`b"..."`) as `Bytes`. Use type suffixes or `as` casts
to specify other types:

```rust,ignore
let message = tvf!(SimpleStringTvf {
    1 => 2,              // signed (i64)
    2 => 4usize,         // unsigned (u64)
    3 => 1 as Unsigned,  // unsigned (u64)
    4 => 2.5 as Float,   // float (f64)
});
```

### Type annotations

Use `as Type` to explicitly set the field type:

| Annotation    | Rust type       | Example                                 |
|---------------|-----------------|-----------------------------------------|
| `as Unsigned` | `u64`           | `1 as Unsigned`                         |
| `as Signed`   | `i64`           | `-5 as Signed`                          |
| `as Float`    | `f64`           | `3.14 as Float`                         |
| `as Byte`     | `u8`            | `22 as Byte`                            |
| `as String`   | `String`        | `b"UTF-8 bytes" as String`              |
| `as Bytes`    | `Bytes`         | `0x01020304 as Bytes`                   |
| `as Date`     | `NaiveDate`     | `"1995-01-10" as Date`                  |
| `as DateTime` | `NaiveDateTime` | `"2023-06-05 15:02:00.000" as DateTime` |
| `as Buffer`   | TVF buffer      | `sub_message as Buffer`                 |

Annotations are case-insensitive. Rust type names are accepted too (`as u32`, `as i16`, `as f32`,
`as str`, `as NaiveDate`, ...), as well as `as Tvf` for `as Buffer`.

Converting a byte-string literal with `as String` happens at compile time and fails compilation if
the bytes are not valid UTF-8.

Type annotations are mandatory when the value is a variable identifier or a complex Rust expression using `( )`.

```rust,ignore
let my_value = "hello";

let message = tvf!(SimpleStringTvf {
    1 => my_value as String,
    2 => (1 + 2 + 3) as Unsigned,
});
```

### Lists

Use `[ ]` to create sequential fields indexed starting from 1:

```rust,ignore
let list = tvf!(SimpleStringTvf [
    "first element",   // index 1
    "second element",  // index 2
    42,                // index 3
]);
```

### Nested buffers

Nest TVF structures inside other TVF messages:

```rust,ignore
let message = tvf!(SimpleStringTvf {
    1 => 2,
    5 => [
        1 as Unsigned,
        2 as Float,
        3,
        "four",
        5 as Byte,
        {
            1 => "nested object",
            2 => 0x00010203 as Bytes,
        }
    ],
    6 => "1995-01-10" as Date,
    7 => false,
    8 => b"UTF-8 bytes" as String,
    200 => "2023-06-05 15:02:00.000" as DateTime,
});
```

Lists can contain nested maps (`{ }`), and maps can contain nested lists (`[ ]`), allowing arbitrary depth.

### Advanced usage

You can define field identifiers using constants or Rust expressions:

```rust,ignore
const MY_FIELD: usize = 1;

let message = tvf!(SimpleStringTvf {
    MY_FIELD       =>   2, // id: 1
    (MY_FIELD + 2) => 100, // id: 3
});
```

Unary operators `!`, `+`, `-`, `&` and `*` are supported on literals, variables and expressions:

```rust,ignore
let my_int: i32 = 4;
let my_ref = &my_int;

let message = tvf!(SimpleStringTvf {
    1 => !true,               // false
    2 => +20,                 //  20
    3 => -my_int   as Signed, //  -4
    4 => *my_ref   as Signed, //   4
    5 => -(20 * 3) as Signed, // -60
});
```

The macro `format!` can be used directly.
Since it always outputs a string, type annotation is not necessary when using it:

```rust,ignore
let message = tvf!(SimpleStringTvf {
    1 => format!("0x{:0>4x}", 33), // "0x0021"
});
```


## Constructing TVF Messages with the derive macros

You can also define TVF messages by applying derive macros on Rust's data types.
The derives in question are:
- `ToTvf` to convert a data type into a TVF message
- `IntoTvf` to consume and convert a data type into a TVF message
- `FromTvf` to reconstruct the data type from a TVF message

Each of the TVF derives also implements its corresponding field trait, allowing to construct hierarchical TVF messages through Rust's data composition:
- `ToField` 
- `IntoField` 
- `FromField` 

The derives come from `prosa_macros`, and the traits from `prosa_utils::msg::tvf`.
The generated code refers to `prosa_utils::msg::tvf`, so `prosa-utils` must be a direct dependency of your crate.


### Basic usage

You can apply the derive macros to either structures or enumerations (unions are not supported).
By default, fields are assigned identifiers in the order they are defined (1, 2, 3, ...).
Those identifiers can be overridden using the `id` attribute.

```rust,ignore
use prosa_macros::{FromTvf, IntoTvf, ToTvf};
use prosa_utils::msg::tvf::{FromTvf, IntoTvf, ToTvf};

const MY_FIELD: usize = 100;

#[derive(Debug, PartialEq, Clone, FromTvf, ToTvf, IntoTvf)]
struct A {
    a: u32,
    
    #[tvf(id = 10)]
    b: bool,
    
    #[tvf(id = MY_FIELD)]
    c: String,
}
```

Structures accept no `#[tvf(...)]` attribute at type level; the type-level attributes below are for enumerations only.

When applied to an enumeration, you have to specify the field used to encode the variant discriminant using the `tag_id` attribute.
The `tag_type` attribute on the other hand is optional with the following possible values:
- `string` (or `str`)
- `byte` (or `u8`)
- `signed` (or `i64`)
- `unsigned` (or `u64`)

```rust,ignore
#[derive(Debug, PartialEq, Clone, FromTvf, ToTvf, IntoTvf)]
#[tvf(tag_id = 123, tag_type = "byte")]
enum B {
    C,
    D { a: u32, b: f32 },
}
```

Without a `tag_type` attribute, the tag type is deduced from the integer type of the enumeration `#[repr]` (`u8` gives `byte`, other unsigned types give `unsigned`, signed types give `signed`).
Without both, or with `#[repr(u128)]`/`#[repr(i128)]`, the tag type is `string`.

With a `string` tag type, a variant is tagged with its name.
With a numeric tag type, a variant is tagged with its explicit discriminant, else the previous variant tag plus one (`0` for the first variant).
In all cases, the `tag` attribute on a variant overrides its tag.
The `default` attribute on a variant makes it the fallback when decoding an unknown tag (only one variant can be the default one).

```rust,ignore
#[repr(u8)]
#[derive(FromTvf, ToTvf, IntoTvf)]
#[tvf(tag_id = 123)]
enum NumEnum {
    /// Variant `NumEnum::F` will be encoded as `msg.put_byte(123, 3)`
    F = 3,

    /// Variant `NumEnum::G` will be encoded as `msg.put_byte(123, 4)` 
    G,

    /// Variant `NumEnum::H` will be encoded as `msg.put_byte(123, 10)`
    #[tvf(tag = 10)]
    H,
}

#[derive(FromTvf, ToTvf, IntoTvf)]
#[tvf(tag_id = 456)]
enum StrEnum {
    /// Variant `StrEnum::Dog` will be encoded as `msg.put_string(456, "Dog")`
    Dog = 3,

    /// Variant `StrEnum::Cat` will be encoded as `msg.put_string(456, "Cat")` 
    Cat,

    /// Variant `StrEnum::Bird` will be encoded as `msg.put_string(456, "toucan")`
    #[tvf(tag = "toucan")]
    Bird,
}
```

A `Vec` is encoded with its elements at identifiers `1..=len`.
Decoding requires these identifiers without gaps, so use a map for sparse fields.

It is also possible to override the conversion method for a specific field using the following attributes with the path to the function to use:
- `to_tvf`
- `into_tvf`
- `from_tvf`

```rust,ignore
use prosa_macros::{FromTvf, IntoTvf, ToTvf};
use prosa_utils::msg::tvf::{Tvf, TvfError};

#[derive(Debug, PartialEq, FromTvf, ToTvf, IntoTvf)]
struct E {
    #[tvf(to_tvf = "custom_to", into_tvf = "custom_into", from_tvf = "custom_from")]
    a: u32,
    b: f32,
}

fn custom_to<TVF: Tvf>(value: &u32, id: usize, msg: &mut TVF) {
    msg.put_unsigned(id, (*value << 4) as u64);
}

fn custom_into<TVF: Tvf>(value: u32, id: usize, msg: &mut TVF) {
    msg.put_unsigned(id, (value << 4) as u64);
}

fn custom_from<TVF: Tvf>(msg: &TVF, id: usize) -> Result<u32, TvfError> {
    msg.get_unsigned(id).map(|value| (value as u32) >> 4)
}
```

Other field attributes are available:
- `default`: when the field is missing from the TVF message, use `Default::default()` instead of returning an error
- `default = "path"`: same, with the value returned by the function at `path`
- `flatten`: write and read the fields of the nested type directly in the parent message instead of a sub-buffer
- `skip`: never write nor read the field; it takes its default value when decoding
- `skip_to_tvf`: never write the field
- `skip_from_tvf`: never read the field; it takes its default value when decoding
- `with = "module"`: use the `to_tvf`, `into_tvf` and `from_tvf` functions of `module` (same signatures as above)

A skipped field takes `Default::default()`, or the value of the `default = "path"` function if set.

```rust,ignore
use prosa_macros::{FromTvf, IntoTvf, ToTvf};
# mod custom {
#     use prosa_utils::msg::tvf::{Tvf, TvfError};
#     pub fn to_tvf<TVF: Tvf>(value: &u32, id: usize, msg: &mut TVF) { msg.put_unsigned(id, *value as u64); }
#     pub fn into_tvf<TVF: Tvf>(value: u32, id: usize, msg: &mut TVF) { msg.put_unsigned(id, value as u64); }
#     pub fn from_tvf<TVF: Tvf>(msg: &TVF, id: usize) -> Result<u32, TvfError> { msg.get_unsigned(id).map(|value| value as u32) }
# }

#[derive(Debug, PartialEq, FromTvf, ToTvf, IntoTvf)]
struct Header {
    version: u8,
}

#[derive(Debug, PartialEq, FromTvf, ToTvf, IntoTvf)]
struct G {
    /// Fields of `Header` are stored in the message of `G` (field 1), not in a sub-buffer
    #[tvf(flatten)]
    header: Header,

    /// Set to `0` when field 2 is missing
    #[tvf(default)]
    count: u32,

    /// Set to `default_ratio()` when field 3 is missing
    #[tvf(default = "default_ratio")]
    ratio: f32,

    /// Never written nor read, set to `Default::default()` when decoding
    #[tvf(skip)]
    cache: Option<String>,

    /// Converted with the `to_tvf`, `into_tvf` and `from_tvf` functions of the module `custom`
    #[tvf(with = "custom")]
    scaled: u32,
}

fn default_ratio() -> f32 {
    1.0
}
```


## Implement your own TVF

If you have your own internal format, you can implement the TVF trait on your own and expose your TVF struct:
```rust,ignore
impl Tvf for MyOwnTvf {
    // All trait methods must be implemented here
}
```

Make sure to also implement:
- `Default`: to create an empty or initial TVF
- `Send`/`Sync`: to safely transfer across threads
- `Clone`: if duplication of buffers is needed
- `Debug`: To enable easy debugging and inspection

### Use integer hashing for TVF fields

TVF field identifiers are integers. When designing a TVF buffer backed by a hash
table, use [`IntHashMap`](https://docs.rs/prosa-utils/latest/prosa_utils/hash/type.IntHashMap.html)
instead of the standard `HashMap`. It uses ProSA's integer hasher and avoids the
overhead of general-purpose hashing for field lookups.

```rust,ignore
use prosa_utils::hash::IntHashMap;

#[derive(Default)]
struct MyOwnTvf {
    fields: IntHashMap<usize, String>,
}
```

`IntHashMap` supports only integer key types, including `usize`, which matches the
field identifiers used by the `Tvf` trait. For an integer set, use
[`IntHashSet`](https://docs.rs/prosa-utils/latest/prosa_utils/hash/type.IntHashSet.html).

## Declare your custom TVF

When you implement your own TVF, you need to expose it in your Cargo.toml metadata, as described for adaptors in [Adaptor declaration](ch02-03-declaration.md).

To do this, add the following to your _Cargo.toml_ file:
```toml
[package.metadata.prosa]
tvf = ["tvf::MyOwnTvf"]
```

Be sure to specify the entire path of your implementation, `tvf::MyOwnTvf`, in this case, if you place it in _src/tvf.rs_.

## Handling sensitive data

At Worldline, since we process payments, messages may contain sensitive data.
This data must not be printed or extracted from the application to ensure security.

To address this, ProSA provides the [`TvfFilter`](https://docs.rs/prosa-utils/latest/prosa_utils/msg/tvf/trait.TvfFilter.html) trait, which allows filtering and masking sensitive fields.

Depending on your message, sensitive fields may vary.
Since `TvfFilter` is a trait, you can implement your own filter tailored to your message format.
