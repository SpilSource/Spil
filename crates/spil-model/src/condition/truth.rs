use std::ops::Not;

/// Result of evaluating a condition against state that may be unknown.
///
/// Kleene logic: `Unknown` only survives when no other operand decides the outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Truth {
    True,
    False,
    Unknown,
}

impl Truth {
    /// Only a definite `True` activates a context or binding.
    pub fn is_active(self) -> bool {
        self == Self::True
    }

    /// Conjunction; `all([])` is `True`. Stops at the first `False`.
    pub fn all(items: impl IntoIterator<Item = Self>) -> Self {
        let mut result = Self::True;
        for item in items {
            match item {
                Self::False => return Self::False,
                Self::Unknown => result = Self::Unknown,
                Self::True => {}
            }
        }
        result
    }

    /// Disjunction; `any([])` is `False`. Stops at the first `True`.
    pub fn any(items: impl IntoIterator<Item = Self>) -> Self {
        let mut result = Self::False;
        for item in items {
            match item {
                Self::True => return Self::True,
                Self::Unknown => result = Self::Unknown,
                Self::False => {}
            }
        }
        result
    }
}

impl From<bool> for Truth {
    fn from(value: bool) -> Self {
        if value { Self::True } else { Self::False }
    }
}

impl Not for Truth {
    type Output = Self;

    fn not(self) -> Self {
        match self {
            Self::True => Self::False,
            Self::False => Self::True,
            Self::Unknown => Self::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Truth::{self, *};

    #[test]
    fn only_true_is_active() {
        assert!(True.is_active());
        assert!(!False.is_active());
        assert!(!Unknown.is_active());
    }

    #[test]
    fn negation() {
        assert_eq!(!True, False);
        assert_eq!(!False, True);
        assert_eq!(!Unknown, Unknown);
    }

    #[test]
    fn all_is_kleene_conjunction() {
        assert_eq!(Truth::all([]), True);
        assert_eq!(Truth::all([True, True]), True);
        assert_eq!(Truth::all([True, Unknown]), Unknown);
        assert_eq!(Truth::all([Unknown, False]), False);
        assert_eq!(Truth::all([False, True]), False);
    }

    #[test]
    fn any_is_kleene_disjunction() {
        assert_eq!(Truth::any([]), False);
        assert_eq!(Truth::any([False, False]), False);
        assert_eq!(Truth::any([False, Unknown]), Unknown);
        assert_eq!(Truth::any([Unknown, True]), True);
        assert_eq!(Truth::any([True, False]), True);
    }

    #[test]
    fn from_bool() {
        assert_eq!(Truth::from(true), True);
        assert_eq!(Truth::from(false), False);
    }
}
