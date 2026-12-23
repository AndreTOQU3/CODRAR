//! Idioma dos textos: português do Brasil ou inglês.
use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set_english(on: bool) {
    ENGLISH.store(on, Ordering::Relaxed);
}

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// Escolhe o texto do idioma atual.
pub fn tr<'a>(pt: &'a str, en: &'a str) -> &'a str {
    if english() { en } else { pt }
}

/// `format!` com um molde para cada idioma.
#[macro_export]
macro_rules! t {
    ($pt:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::english() { format!($en $(, $arg)*) } else { format!($pt $(, $arg)*) }
    };
}

/// O Windows está em português do Brasil?
pub fn system_is_brazilian() -> bool {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        unsafe { GetUserDefaultUILanguage() == 0x0416 }
    }
    #[cfg(not(windows))]
    {
        std::env::var("LANG").is_ok_and(|l| l.starts_with("pt_BR"))
    }
}
