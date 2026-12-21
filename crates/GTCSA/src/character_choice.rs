/// Playable character identity shared by the launch UI and network protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharacterChoice {
    Sul,
    Botty,
    Ninja,
    Swat,
    SciFi,
    Punk,
    Ronan,
}

impl CharacterChoice {
    pub const ALL: [Self; 7] = [
        Self::Sul,
        Self::Botty,
        Self::Ninja,
        Self::Swat,
        Self::SciFi,
        Self::Punk,
        Self::Ronan,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sul => "sul",
            Self::Botty => "botty",
            Self::Ninja => "ninja",
            Self::Swat => "swat",
            Self::SciFi => "scifi",
            Self::Punk => "punk",
            Self::Ronan => "ronan",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Sul => "Sul",
            Self::Botty => "Botty",
            Self::Ninja => "Ninja",
            Self::Swat => "Swat",
            Self::SciFi => "Sci-Fi",
            Self::Punk => "Punk",
            Self::Ronan => "Ronan",
        }
    }

    pub fn cycle(self, direction: i32) -> Self {
        let index = Self::ALL
            .iter()
            .position(|choice| *choice == self)
            .unwrap_or(0) as i32;
        let next = (index + direction.signum()).rem_euclid(Self::ALL.len() as i32) as usize;
        Self::ALL[next]
    }

    pub fn from_str(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "botty" => Self::Botty,
            "ninja" => Self::Ninja,
            "swat" => Self::Swat,
            "scifi" | "sci-fi" => Self::SciFi,
            "punk" => Self::Punk,
            "ronan" => Self::Ronan,
            _ => Self::Sul,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CharacterChoice;

    #[test]
    fn choices_round_trip_and_cycle_in_the_ui_order() {
        for choice in CharacterChoice::ALL {
            assert_eq!(CharacterChoice::from_str(choice.as_str()), choice);
            assert!(!choice.display_name().is_empty());
        }
        assert_eq!(CharacterChoice::from_str("RONAN"), CharacterChoice::Ronan);
        assert_eq!(CharacterChoice::Sul.cycle(-1), CharacterChoice::Ronan);
        assert_eq!(CharacterChoice::Ronan.cycle(1), CharacterChoice::Sul);
    }
}
