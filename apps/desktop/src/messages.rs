#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English,
    Italian,
}

pub struct Messages {
    pub code: &'static str,
    pub name: &'static str,
    pub projects: &'static str,
    pub empty: &'static str,
    pub close: &'static str,
}

impl Language {
    pub fn from_locale(locale: Option<&str>) -> Self {
        match locale.and_then(|tag| tag.split('-').next()) {
            Some(code) if code.eq_ignore_ascii_case("it") => Self::Italian,
            _ => Self::English,
        }
    }

    pub fn other(self) -> Self {
        match self {
            Self::English => Self::Italian,
            Self::Italian => Self::English,
        }
    }

    pub fn messages(self) -> Messages {
        match self {
            Self::English => Messages {
                code: "en",
                name: "English",
                projects: "Projects",
                empty: "No projects yet",
                close: "Close Axiom",
            },
            Self::Italian => Messages {
                code: "it",
                name: "Italiano",
                projects: "Progetti",
                empty: "Nessun progetto",
                close: "Chiudi Axiom",
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Language;

    #[test]
    fn recognizes_italian_and_falls_back_to_english() {
        for locale in ["it", "it-IT", "IT-CH"] {
            assert_eq!(Language::from_locale(Some(locale)), Language::Italian);
        }
        for locale in [None, Some(""), Some("en-US"), Some("itx"), Some("fr")] {
            assert_eq!(Language::from_locale(locale), Language::English);
        }
    }
}
