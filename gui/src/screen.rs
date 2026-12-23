//! The window program's own screens, drawn in the page's style: a blank one
//! while the service is being reached, and one line with one button when
//! it does not answer. Rendering is pure.

use gluono::config::Theme;
use gluono::errors::Refusal;
use gluono::words::{Language, Words};

use crate::constants::{SCREEN_STYLE, SCREEN_TEMPLATE};

/// Returns a text with the characters HTML reserves escaped.
fn html_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A screen the window program draws itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// The page's background alone, while the service is being reached.
    Waiting,
    /// The wording of `service_unreachable` and one button that tries again.
    Unreachable,
}

/// The renderer of the window program's screens.
#[derive(Debug, Clone)]
pub struct ScreenRenderer {
    language: Language,
    theme: Theme,
    retry_url: String,
}

impl ScreenRenderer {
    /// Returns the renderer of the screens in a language and a theme.
    ///
    /// # Arguments
    ///
    /// * `retry_url` - The address the button navigates to.
    pub fn new(language: Language, theme: Theme, retry_url: String) -> Self {
        Self {
            language,
            theme,
            retry_url,
        }
    }

    /// Returns a screen's whole HTML.
    pub fn render(&self, screen: Screen) -> String {
        let content = match screen {
            Screen::Waiting => String::new(),
            Screen::Unreachable => {
                let words = Words::new(self.language);
                format!(
                    "<div class=\"card\"><div class=\"feat\"><span class=\"dot bad\"></span>\
                     <div class=\"body\"><div class=\"title\">{}</div></div>\
                     <form class=\"row_actions\" method=\"get\" action=\"{}\">\
                     <button type=\"submit\" class=\"bordered\">{}</button></form></div></div>",
                    html_text(&words.refusal(&Refusal::service_unreachable())),
                    html_text(&self.retry_url),
                    html_text(&words.word("gui.retry", &[])),
                )
            }
        };
        let language = match self.language {
            Language::English => "en",
            Language::Chinese => "zh-CN",
        };
        let theme = match self.theme {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        };
        SCREEN_TEMPLATE
            .replace("{style}", SCREEN_STYLE)
            .replace("{language}", language)
            .replace("{theme}", theme)
            .replace("{content}", &content)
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
    fn the_unreachable_screen_has_one_line_and_one_button() {
        let renderer = ScreenRenderer::new(
            Language::Chinese,
            Theme::Dark,
            "gluono://localhost/retry".to_owned(),
        );
        let html = renderer.render(Screen::Unreachable);
        assert!(html.contains("<html lang=\"zh-CN\" data-theme=\"dark\">"));
        assert!(html.contains("<div class=\"title\">Gluono 的服务没有响应。</div>"));
        assert!(html.contains("action=\"gluono://localhost/retry\""));
        assert_eq!(html.matches("<button").count(), 1);
        assert!(html.contains(">重试</button>"));
        assert!(html.contains("--color-accent: #22d3ee;"));
        assert!(!html.contains("{content}"));
    }

    #[test]
    fn the_waiting_screen_is_the_background_alone() {
        let renderer = ScreenRenderer::new(
            Language::English,
            Theme::System,
            "http://gluono.localhost/retry".to_owned(),
        );
        let html = renderer.render(Screen::Waiting);
        assert!(html.contains("<div id=\"content\"></div>"));
        assert!(html.contains("data-theme=\"system\""));
    }

    #[test]
    fn a_text_is_escaped() {
        assert_eq!(
            html_text("<a href=\"x\">&"),
            "&lt;a href=&quot;x&quot;&gt;&amp;"
        );
    }
}
