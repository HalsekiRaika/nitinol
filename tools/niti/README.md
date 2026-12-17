# niti

A schema lock for [nitinol](https://github.com/HalsekiRaika/nitinol)
declarations. niti reads the wire shape of every event and snapshot of a
workspace from inside the compiler, keeps it in `.nitinol/lock/`, and fails a
check when a shape, a revision or a content type changes without the lock
being updated.

## Install

niti runs the compiler's own libraries through `niti-driver`, which is
built with, and runs on, a nightly toolchain that has the `rustc-dev`
component:

```sh
rustup toolchain install nightly-2026-10-30 --component rustc-dev llvm-tools
cargo +nightly-2026-10-30 install niti niti-driver --locked
```

This installs three binaries next to each other: `niti` and `cargo-niti` of
the `niti` package, and `niti-driver`, which niti runs in place of the
compiler. Install both packages of one version with one toolchain.

niti runs the `niti-driver` beside it, or the one `NITI_DRIVER` names:

```sh
NITI_DRIVER=/path/to/niti-driver niti lock check
```

Without rustup, put the nightly toolchain's `cargo` and `rustc` first on
`PATH`: niti runs the `cargo` and `rustc` on `PATH` when no rustup toolchain
is named.

### Nix

`tools/niti` is a flake of its own that packages niti together with the
nightly it is built with, so nothing is installed through rustup:

```sh
nix run github:HalsekiRaika/nitinol?dir=tools/niti -- lock check
```

To have `niti` and `cargo niti` in another project's development shell, take
the flake as an input and add its package:

```nix
inputs.niti = {
  url = "github:HalsekiRaika/nitinol?dir=tools/niti";
  inputs.nixpkgs.follows = "nixpkgs";
};
# in a devShell:
buildInputs = [ inputs.niti.packages.${system}.default ];
```

The flake also offers `overlays.default`, which adds `pkgs.niti`. The
package wraps `niti` and `cargo-niti` so that they run the pinned nightly's
`cargo` and `rustc`, whichever toolchain the shell's `PATH` starts with. The
nightly is pinned by date in `flake.nix` next to `rust-toolchain.toml`; the
two move together.

The nitinol repository's own flake takes this package as an input: there,
`nix run .#niti -- lock check` and `nix develop` use it.

## Usage

```sh
cargo +nightly-2026-10-30 niti lock update   # write the lock
cargo +nightly-2026-10-30 niti lock check    # compare the workspace with it
```

`cargo niti …` and `niti …` run the same commands. Each takes
`--manifest-path <Cargo.toml>` for a workspace other than the one of the
current directory.

- `lock update` writes the document of every declaration, the hashes of the
  declared functions and the versions of the crates the declarations depend
  on to `.nitinol/lock/` under the workspace root. A crate's version is that
  of the package whose artifact the compiler read the crate from, so a crate
  the declarations depend on in several versions is locked with each of
  them.
- `lock check` compares them with `.nitinol/lock/` and prints a summary.
- `shape dump [--out <dir>]` writes the documents to stdout, or one file each
  under `<dir>`.
- `shape show <path>` prints the locked document of a declaration as a tree.

Commit `.nitinol/lock/` with the code.

## Configuration

A `niti.toml` next to the `Cargo.toml` of a package names the declarations
of the package left out of the lock and the functions whose bodies are
hashed into the lock:

```toml
[lock]
unlocked = ["shop.order.Draft"]
functions = ["shop_events::upcast::order_placed_v1"]
```

The `niti.toml` at the workspace root also says how `lock check` reports a
change of the versions of each crate from outside the workspace that the
locked declarations depend on. A crate it does not name is `warn`.

```toml
[workspace.lock.crates]
uuid = "error"   # "warn" | "error" | "ignore"
```

The versions are those of the artifacts the compiler read the crates from,
and `.nitinol/lock/crates.json` lists each version of a crate with the
declarations depending on it. A crate the declarations depend on in two
versions, here `jiff`, is listed with both:

```json
{
  "jiff": [
    { "version": "0.2.24", "declarations": ["shop.order.Legacy"] },
    { "version": "1.1.1", "declarations": ["shop.order.Placed"] }
  ]
}
```

`lock check` compares the set of versions of each crate with the lock, and
reports one that differs with both sets, such as
`locked: 0.2.24, 1.1.1 -> current: 0.2.29, 1.1.1`. A `crates.json` written by
an earlier niti, of one version per crate, stops `lock check`; `lock update`
rewrites it.

## What niti reads from nitinol-contract

niti does not link nitinol. It finds the declarations in the compiled
workspace by name:

| Crate | Trait | Items |
|-------|-------|-------|
| `nitinol_contract` | `Event` | `EVENT_TYPE`, `REVISION`, `Codec` |
| `nitinol_contract` | `Snapshot` | `SNAPSHOT_TYPE`, `REVISION`, `Codec` |
| `nitinol_contract` | `Format` | `CONTENT_TYPE`, of the `Codec` |
| `nitinol_eventsource` | `SystemEvent` | `EVENT_TYPE`, `REVISION`, `CONTENT_TYPE` |

`EVENT_TYPE` and `SNAPSHOT_TYPE` are `&'static EventType`, where `EventType`
is a newtype of `str`. `CONTENT_TYPE` is a `MediaType`, a newtype of
`&'static str`. `REVISION` is a `u32`.

A workspace whose dependency graph has no `nitinol-contract`, or a crate that
depends on a `nitinol_contract` or `nitinol_eventsource` without the trait
niti looks for, fails rather than passes with no declaration: that version of
nitinol is not one this niti understands.

### What the `info` of a document says of serde

Each locked document ends with an `info` block that `lock check` does not
compare: the Rust type, its codec, its crate, and `serialize` /
`deserialize`, which say how the declaring crate implements serde's
`Serialize` / `Deserialize` for the type: `derived` by `#[derive]`, `manual`
by hand, or `absent`. The note is for whoever reads a lock diff: a `manual`
implementation decides the bytes outside the shape niti records, so it is a
candidate for `[lock] functions`.

serde's attributes get no other treatment: every derive helper attribute
other than nitinol's own `event` and `snapshot` (`serde`, `prost`, `borsh`,
…) is recorded in the shape as its tokens, and none is interpreted.

niti looks for the traits in the `serde_core` crate, where serde keeps them
since 1.0.220. A workspace on an older serde shows `absent` for a type that
does derive them.

## Exit codes

| Code | Meaning |
|------|---------|
| 0 | Success. |
| 1 | `lock check` found a mismatch, or a change of a crate set to `error`. |
| 2 | The toolchain, `cargo`, the compiler or a file niti reads failed. |

## Toolchain

`niti-driver -V` names the version of niti it is of, the toolchain it was
built with and the compiler it links. Before compiling anything, niti stops
with exit code 2 when the driver is of another version of niti, or when the
compiler of the toolchain niti runs on is not the one the driver links.

With `cargo +<toolchain> niti`, or with `RUSTUP_TOOLCHAIN` set, niti runs on
that toolchain. Otherwise niti chooses the toolchain it was built with
itself, so `cargo niti` and `niti` work wherever rustup's default toolchain
is another one.

The toolchain moves with niti's releases: a new release of niti is built
with a newer nightly, and installing it means installing that toolchain
first.

## Development

`tools/niti` is a workspace of its own, of three packages: `niti`, the
command line, which builds on stable; `niti-driver`, which links the
compiler; and `niti-internal`, what the two share. Its `rust-toolchain.toml`
builds all three with the nightly. `niti`'s tests run the `niti-driver`
built beside `niti`, so test the whole workspace:

```sh
cargo test --workspace
```
