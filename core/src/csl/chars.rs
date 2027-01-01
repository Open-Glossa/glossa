//! Character and string tests with the same meaning as Go's unicode and strings packages, so that
//! both builds of the processor render alike.
use unicode_properties::{GeneralCategory, GeneralCategoryGroup, UnicodeGeneralCategory};

pub fn is_letter(c: char) -> bool {
    c.general_category_group() == GeneralCategoryGroup::Letter
}

pub fn is_digit(c: char) -> bool {
    c.general_category() == GeneralCategory::DecimalNumber
}

pub fn is_upper(c: char) -> bool {
    c.general_category() == GeneralCategory::UppercaseLetter
}

pub fn is_lower(c: char) -> bool {
    c.general_category() == GeneralCategory::LowercaseLetter
}

/// The single-character upper case, leaving characters that would grow (ß) as they are.
pub fn upper(c: char) -> char {
    let mut u = c.to_uppercase();
    match (u.next(), u.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

pub fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

pub fn to_upper(s: &str) -> String {
    s.chars().map(upper).collect()
}

pub fn to_lower(s: &str) -> String {
    s.chars().map(lower).collect()
}

pub fn fields(s: &str) -> Vec<&str> {
    s.split_whitespace().collect()
}

/// A number with optional sign, else def.
pub fn atoi_or(s: &str, def: i64) -> i64 {
    s.trim().parse().unwrap_or(def)
}

pub fn contains_any(s: &str, set: &str) -> bool {
    s.chars().any(|c| set.contains(c))
}
