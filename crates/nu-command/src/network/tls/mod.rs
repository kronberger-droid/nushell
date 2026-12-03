//! TLS support for networking commands.
//!
//! This module is available when the `network` feature is enabled. It requires
//! at least one of the `native-tls` or `rustls-tls` features to be selected.
//!
//! The features are additive. If both are enabled, `native-tls` backs
//! [`tls_config`], since it is the one that has to be opted into on top of the
//! default `rustls-tls`. The `rustls` items like [`CRYPTO_PROVIDER`] stay
//! available whenever `rustls-tls` is enabled, so callers that set the crypto
//! provider keep compiling either way.
//!
//! See [`tls_config`] for how to get a TLS connector.

#[cfg(feature = "native-tls")]
mod impl_native_tls;

#[cfg(feature = "rustls-tls")]
mod impl_rustls;

#[cfg(feature = "native-tls")]
pub use impl_native_tls::tls_config;

#[cfg(feature = "rustls-tls")]
pub use impl_rustls::{CRYPTO_PROVIDER, NuCryptoProvider};

#[cfg(all(feature = "rustls-tls", feature = "os"))]
pub use impl_rustls::native_certs;

#[cfg(all(feature = "rustls-tls", not(feature = "native-tls")))]
pub use impl_rustls::tls_config;

#[cfg(all(not(feature = "native-tls"), not(feature = "rustls-tls")))]
compile_error!(
    "No TLS backend enabled. Please enable either the `native-tls` or `rustls-tls` feature."
);
