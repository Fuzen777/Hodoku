//! Which Hodoku this is: the daily one, or Hodoku Dev, which runs beside it and never touches its data.

/// Every debug build is Dev, and so is an optimized one compiled with `FUZEN_CHANNEL=dev`. The same rule as
/// `tauri_plugin_fuzen_dev::is_dev_build!`, which the command line can't use without the whole of Tauri.
pub const IS_DEV_BUILD: bool = cfg!(debug_assertions)
    || match option_env!("FUZEN_CHANNEL") {
        Some(channel) => matches!(channel.as_bytes(), b"dev"),
        None => false,
    };

pub const APP_IDENTIFIER: &str = if IS_DEV_BUILD {
    "io.github.fuzen777.hodoku.dev"
} else {
    "io.github.fuzen777.hodoku"
};

/// The folder of `%LocalAppData%` that holds the archive passwords.
pub const PASSWORDS_FOLDER: &str = if IS_DEV_BUILD {
    APP_IDENTIFIER
} else {
    "Hodoku"
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_build_is_dev_and_keeps_its_own_passwords() {
        const { assert!(IS_DEV_BUILD) };
        assert_eq!(APP_IDENTIFIER, "io.github.fuzen777.hodoku.dev");
        assert_ne!(PASSWORDS_FOLDER, "Hodoku");
    }
}
