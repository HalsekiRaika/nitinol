//! The environment variables `niti` and `niti-driver` read or set, each a
//! constant whose value is its own name.

macro_rules! declare_const {
    ($($(#[$attr:meta])* $name:ident),* $(,)?) => {
        $(
            $(#[$attr])*
            pub const $name: &str = stringify!($name);
        )*
    };
}

declare_const!(
    /// What `niti` hands every compilation `niti-driver` runs, as the JSON of
    /// [`crate::protocol::Settings`].
    NITI_SETTINGS,
    /// The `niti-driver` `niti` runs, in place of the one beside `niti`.
    NITI_DRIVER,
    /// The rustup toolchain, which the rustup proxies `cargo` and `rustc` run.
    RUSTUP_TOOLCHAIN,
    /// How rustup chose `RUSTUP_TOOLCHAIN`, `default` when nobody did.
    RUSTUP_TOOLCHAIN_SOURCE,
    /// The directory rustup keeps its toolchains in.
    RUSTUP_HOME,
    /// The program `cargo` runs in place of the compiler for workspace members.
    RUSTC_WORKSPACE_WRAPPER,
    /// The program `cargo` runs in place of the compiler for every crate.
    RUSTC_WRAPPER,
    /// The compiler `cargo` runs.
    RUSTC,
    /// The `cargo` that started the process.
    CARGO,
);
