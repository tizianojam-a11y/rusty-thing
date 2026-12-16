//! Le librerie PDF di `vendor/` chiedono la libreria standard solo per contenitori, puntatori contati e conti in virgola
//! mobile: cose che qui ci sono anche senza sistema operativo. Questo crate le offre agli stessi indirizzi, così nei loro
//! sorgenti non cambia quasi niente:
//!
//! ```ignore
//! #![no_std]
//! extern crate rusty_std as std;
//! use std::prelude::*;   // in ogni file
//! ```
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub use alloc::{borrow, boxed, fmt, format, rc, string, vec};
pub use core::{any, array, cell, cmp, convert, f32, f64, hash, iter, mem, num, ops, slice, str};

pub mod prelude {
    pub use crate::Float;
    pub use alloc::{borrow::ToOwned, boxed::Box, format, string::String, string::ToString, vec, vec::Vec};
}

pub mod collections {
    pub use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
    pub type FxHashMap<K, V> = hashbrown::HashMap<K, V, rustc_hash::FxBuildHasher>;
    pub type HashMap<K, V> = FxHashMap<K, V>;
    pub type HashSet<K> = hashbrown::HashSet<K, rustc_hash::FxBuildHasher>;
    pub use hashbrown::hash_map;
}

pub mod sync {
    pub use alloc::sync::{Arc, Weak};
    pub use spin::Lazy as LazyLock;

    /// Come quello della libreria standard, ma chi lo tiene non può essere morto: `lock` non sbaglia mai.
    pub struct Mutex<T>(spin::Mutex<T>);

    impl<T> Mutex<T> {
        pub const fn new(value: T) -> Self {
            Self(spin::Mutex::new(value))
        }

        pub fn lock(&self) -> Result<spin::MutexGuard<'_, T>, core::convert::Infallible> {
            Ok(self.0.lock())
        }
    }

    pub struct OnceLock<T>(spin::Once<T>);

    impl<T> Default for OnceLock<T> {
        fn default() -> Self {
            Self::new()
        }
    }

    impl<T: core::fmt::Debug> core::fmt::Debug for OnceLock<T> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            self.0.get().fmt(f)
        }
    }

    impl<T> OnceLock<T> {
        pub const fn new() -> Self {
            Self(spin::Once::new())
        }

        pub fn get(&self) -> Option<&T> {
            self.0.get()
        }

        pub fn get_or_init(&self, make: impl FnOnce() -> T) -> &T {
            self.0.call_once(make)
        }
    }
}

macro_rules! float {
    ($($name:ident($($arg:ident: $kind:ty),*) = $single:ident, $double:ident;)*) => {
        /// I conti che `core` non ha.
        pub trait Float: Sized {
            $(fn $name(self $(, $arg: $kind)*) -> Self;)*
            fn powi(self, n: i32) -> Self;
        }
        impl Float for f32 {
            $(fn $name(self $(, $arg: $kind)*) -> Self { libm::$single(self $(, $arg)*) })*
            fn powi(self, n: i32) -> Self { let mut out = 1.0; for _ in 0..n.unsigned_abs().min(64) { out *= self; } if n < 0 { 1.0 / out } else { out } }
        }
        impl Float for f64 {
            $(fn $name(self $(, $arg: $kind)*) -> Self { libm::$double(self $(, $arg)*) })*
            fn powi(self, n: i32) -> Self { let mut out = 1.0; for _ in 0..n.unsigned_abs().min(64) { out *= self; } if n < 0 { 1.0 / out } else { out } }
        }
    };
}

float! {
    sqrt() = sqrtf, sqrt;
    floor() = floorf, floor;
    ceil() = ceilf, ceil;
    round() = roundf, round;
    trunc() = truncf, trunc;
    sin() = sinf, sin;
    cos() = cosf, cos;
    tan() = tanf, tan;
    ln() = logf, log;
    log2() = log2f, log2;
    log10() = log10f, log10;
    exp() = expf, exp;
    atan2(x: Self) = atan2f, atan2;
    hypot(y: Self) = hypotf, hypot;
    powf(n: Self) = powf, pow;
}
