//! The reason of a request to quit that an install sends to a running
//! Gluono program, and its message on the pipe of Windows.

use crate::constants::{PLATFORM_QUIT_MESSAGE, PLATFORM_QUIT_UPGRADE_MESSAGE};

/// The reason a running program is asked to quit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuitReason {
    /// A removal: the program quits.
    Quit,
    /// An upgrade: the program quits, and the install starts it again.
    Upgrade,
}

impl QuitReason {
    /// Returns the reason a pipe's message names, or `None` for any other
    /// bytes. A line ending after the word is allowed.
    pub fn from_message(message: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(message).ok()?.trim_end();
        if text == PLATFORM_QUIT_MESSAGE {
            Some(Self::Quit)
        } else if text == PLATFORM_QUIT_UPGRADE_MESSAGE {
            Some(Self::Upgrade)
        } else {
            None
        }
    }
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[test]
    fn each_message_names_its_reason() {
        assert_eq!(QuitReason::from_message(b"quit"), Some(QuitReason::Quit));
        assert_eq!(
            QuitReason::from_message(b"upgrade\r\n"),
            Some(QuitReason::Upgrade)
        );
    }

    #[test]
    fn any_other_message_names_none() {
        for message in [
            &b""[..],
            b"Quit",
            b" quit",
            b"quitx",
            b"upgrade now",
            b"\xff",
        ] {
            assert_eq!(QuitReason::from_message(message), None, "{message:?}");
        }
    }
}
