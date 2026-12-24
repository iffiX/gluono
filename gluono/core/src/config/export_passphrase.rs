//! The passphrase of an export: the rule it meets and the estimate of its
//! strength. The command line and the service judge by this file, and the
//! page's estimate in `gluono/frontend/app.js` is pinned to it by a table of cases.

use crate::config::Secret;
use crate::constants::{
    EXPORT_PASSPHRASE_FAIR_BITS, EXPORT_PASSPHRASE_GOOD_BITS, EXPORT_PASSPHRASE_LENGTH_MIN,
    EXPORT_PASSPHRASE_POOL_DIGIT, EXPORT_PASSPHRASE_POOL_LOWERCASE, EXPORT_PASSPHRASE_POOL_SYMBOL,
    EXPORT_PASSPHRASE_POOL_UPPERCASE, EXPORT_PASSPHRASE_STRONG_BITS,
};
use crate::errors::Refusal;

/// Returns the strength of a passphrase and the first part of the rule it
/// misses. The estimate is the characters times the bits of the pool of
/// the classes present.
pub fn passphrase_strength(text: &str) -> PassphraseStrength {
    let length = text.chars().count();
    let has_lowercase = text.chars().any(|c| c.is_ascii_lowercase());
    let has_uppercase = text.chars().any(|c| c.is_ascii_uppercase());
    let has_digit = text.chars().any(|c| c.is_ascii_digit());
    let has_symbol = text.chars().any(|c| !c.is_ascii_alphanumeric());
    let pool: u32 = [
        (has_lowercase, EXPORT_PASSPHRASE_POOL_LOWERCASE),
        (has_uppercase, EXPORT_PASSPHRASE_POOL_UPPERCASE),
        (has_digit, EXPORT_PASSPHRASE_POOL_DIGIT),
        (has_symbol, EXPORT_PASSPHRASE_POOL_SYMBOL),
    ]
    .iter()
    .filter(|(is_present, _)| *is_present)
    .map(|(_, size)| size)
    .sum();
    let bits = if pool == 0 {
        0
    } else {
        (length as f64 * f64::from(pool).log2()).floor() as u32
    };
    let shortfall = if length < EXPORT_PASSPHRASE_LENGTH_MIN {
        Some(PassphraseShortfall::TooShort)
    } else if !has_lowercase {
        Some(PassphraseShortfall::LowercaseMissing)
    } else if !has_uppercase {
        Some(PassphraseShortfall::UppercaseMissing)
    } else if !has_digit {
        Some(PassphraseShortfall::DigitMissing)
    } else {
        None
    };
    let grade = match shortfall {
        Some(PassphraseShortfall::TooShort) => PassphraseGrade::TooShort,
        Some(_) => PassphraseGrade::TooPlain,
        None if bits >= EXPORT_PASSPHRASE_STRONG_BITS => PassphraseGrade::Strong,
        None if bits >= EXPORT_PASSPHRASE_GOOD_BITS => PassphraseGrade::Good,
        None if bits >= EXPORT_PASSPHRASE_FAIR_BITS => PassphraseGrade::Fair,
        None => PassphraseGrade::Weak,
    };
    PassphraseStrength {
        bits,
        grade,
        shortfall,
    }
}

/// The strength of a passphrase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PassphraseStrength {
    /// The estimated bits a guesser searches.
    pub bits: u32,
    /// The grade the window and the command line show.
    pub grade: PassphraseGrade,
    /// The first part of the rule the passphrase misses, or `None` when it
    /// meets the rule.
    pub shortfall: Option<PassphraseShortfall>,
}

/// The grade of a passphrase, from short of the rule to strong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassphraseGrade {
    /// Fewer characters than the rule takes.
    TooShort,
    /// Long enough, without a class the rule requires.
    TooPlain,
    /// Meets the rule, under `EXPORT_PASSPHRASE_FAIR_BITS`.
    Weak,
    /// From `EXPORT_PASSPHRASE_FAIR_BITS`.
    Fair,
    /// From `EXPORT_PASSPHRASE_GOOD_BITS`.
    Good,
    /// From `EXPORT_PASSPHRASE_STRONG_BITS`.
    Strong,
}

/// A part of the rule a passphrase misses, in the order the rule checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassphraseShortfall {
    /// Fewer than `EXPORT_PASSPHRASE_LENGTH_MIN` characters.
    TooShort,
    /// No lowercase letter.
    LowercaseMissing,
    /// No uppercase letter.
    UppercaseMissing,
    /// No digit.
    DigitMissing,
}

impl PassphraseShortfall {
    /// Returns the refusal that names the missing part.
    pub fn refusal(self) -> Refusal {
        match self {
            Self::TooShort => Refusal::passphrase_too_short(EXPORT_PASSPHRASE_LENGTH_MIN),
            Self::LowercaseMissing => Refusal::passphrase_lowercase_missing(),
            Self::UppercaseMissing => Refusal::passphrase_uppercase_missing(),
            Self::DigitMissing => Refusal::passphrase_digit_missing(),
        }
    }
}

/// A passphrase that meets the rule. Its `Debug` prints a mask.
#[derive(Debug, Clone)]
pub struct ExportPassphrase(Secret);

impl ExportPassphrase {
    /// Returns the passphrase when it meets the rule.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `passphrase_too_short`,
    /// `passphrase_lowercase_missing`, `passphrase_uppercase_missing` or
    /// `passphrase_digit_missing`, the first part of the rule it misses.
    pub fn new(passphrase: Secret) -> Result<Self, Refusal> {
        match passphrase_strength(passphrase.expose()).shortfall {
            Some(shortfall) => Err(shortfall.refusal()),
            None => Ok(Self(passphrase)),
        }
    }

    /// Returns the passphrase, for the encryption that needs it.
    pub fn secret(&self) -> &Secret {
        &self.0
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
    use crate::errors::RefusalCode;

    // Each passphrase, its estimated bits, its grade and the first part of
    // the rule it misses. gluono/frontend/tests/app.test.js checks the page's
    // estimate in gluono/frontend/app.js against this table.
    const PASSPHRASE_CASES: [(&str, u32, PassphraseGrade, Option<PassphraseShortfall>); 22] = [
        (
            "",
            0,
            PassphraseGrade::TooShort,
            Some(PassphraseShortfall::TooShort),
        ),
        (
            "a",
            4,
            PassphraseGrade::TooShort,
            Some(PassphraseShortfall::TooShort),
        ),
        (
            "Abc1234",
            41,
            PassphraseGrade::TooShort,
            Some(PassphraseShortfall::TooShort),
        ),
        (
            "ABCDEFG1",
            41,
            PassphraseGrade::TooPlain,
            Some(PassphraseShortfall::LowercaseMissing),
        ),
        (
            "abcdefgh",
            37,
            PassphraseGrade::TooPlain,
            Some(PassphraseShortfall::UppercaseMissing),
        ),
        (
            "abcdefg1",
            41,
            PassphraseGrade::TooPlain,
            Some(PassphraseShortfall::UppercaseMissing),
        ),
        (
            "Abcdefgh",
            45,
            PassphraseGrade::TooPlain,
            Some(PassphraseShortfall::DigitMissing),
        ),
        (
            "Abcdefg!",
            51,
            PassphraseGrade::TooPlain,
            Some(PassphraseShortfall::DigitMissing),
        ),
        (
            "12345678",
            26,
            PassphraseGrade::TooPlain,
            Some(PassphraseShortfall::LowercaseMissing),
        ),
        (
            "!!!!!!!!",
            40,
            PassphraseGrade::TooPlain,
            Some(PassphraseShortfall::LowercaseMissing),
        ),
        ("Abcdefg1", 47, PassphraseGrade::Weak, None),
        ("Abcdefg1!", 59, PassphraseGrade::Weak, None),
        ("Abcdefgh1234", 71, PassphraseGrade::Fair, None),
        ("Abcdefg1!xyz", 78, PassphraseGrade::Fair, None),
        ("Abcdefgh1234!", 85, PassphraseGrade::Good, None),
        ("Abcdefgh12345678", 95, PassphraseGrade::Good, None),
        ("Abcdefgh123456789", 101, PassphraseGrade::Strong, None),
        ("Abcdefgh1234!@#$", 105, PassphraseGrade::Strong, None),
        ("Ab1 cd2 ef3 gh4", 98, PassphraseGrade::Good, None),
        ("Lab-Export-2026", 98, PassphraseGrade::Good, None),
        ("口令Abc12345", 65, PassphraseGrade::Fair, None),
        ("Ünïcode1Abc", 72, PassphraseGrade::Fair, None),
    ];

    #[test]
    fn each_case_has_its_bits_grade_and_shortfall() {
        for (text, bits, grade, shortfall) in PASSPHRASE_CASES {
            assert_eq!(
                passphrase_strength(text),
                PassphraseStrength {
                    bits,
                    grade,
                    shortfall
                },
                "{text}"
            );
        }
    }

    #[test]
    fn the_rule_accepts_what_misses_nothing() {
        for (text, _, _, shortfall) in PASSPHRASE_CASES {
            let accepted = ExportPassphrase::new(Secret::new(text.to_owned()));
            match shortfall {
                None => assert_eq!(accepted.unwrap().secret().expose(), text),
                Some(shortfall) => assert_eq!(accepted.unwrap_err(), shortfall.refusal(), "{text}"),
            }
        }
    }

    #[test]
    fn each_shortfall_has_its_code() {
        let codes = [
            (
                PassphraseShortfall::TooShort,
                RefusalCode::PassphraseTooShort,
            ),
            (
                PassphraseShortfall::LowercaseMissing,
                RefusalCode::PassphraseLowercaseMissing,
            ),
            (
                PassphraseShortfall::UppercaseMissing,
                RefusalCode::PassphraseUppercaseMissing,
            ),
            (
                PassphraseShortfall::DigitMissing,
                RefusalCode::PassphraseDigitMissing,
            ),
        ];
        for (shortfall, code) in codes {
            assert_eq!(shortfall.refusal().code(), code);
        }
        assert_eq!(
            PassphraseShortfall::TooShort.refusal().parameters(),
            &[("count", "8".to_owned())]
        );
    }

    #[test]
    fn the_passphrase_prints_a_mask() {
        let passphrase = ExportPassphrase::new(Secret::new("Planted-Pass-77".to_owned())).unwrap();
        assert!(!format!("{passphrase:?}").contains("Planted-Pass-77"));
    }
}
