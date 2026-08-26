use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobPattern {
    raw: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobError {
    EmptyPattern,
    UnterminatedClass,
    EmptyClass,
    InvalidRange,
    InvalidDoubleStar,
}

impl GlobPattern {
    pub fn parse(pattern: &str) -> Result<Self, GlobError> {
        if pattern.is_empty() {
            return Err(GlobError::EmptyPattern);
        }

        for component in pattern.split('/') {
            if component == "**" {
                continue;
            }
            if component.contains("**") {
                return Err(GlobError::InvalidDoubleStar);
            }
            validate_segment(component)?;
        }

        Ok(Self {
            raw: pattern.to_string(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.raw
    }

    pub fn matches(&self, candidate_path: &str) -> bool {
        let pattern_components: Vec<&str> = self.raw.split('/').collect();
        let candidate_components: Vec<&str> = candidate_path.split('/').collect();
        matches_components(&pattern_components, &candidate_components)
    }
}

fn validate_segment(segment: &str) -> Result<(), GlobError> {
    let chars: Vec<char> = segment.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] != '[' {
            index += 1;
            continue;
        }

        let start = index + 1;
        let mut end = start;
        while end < chars.len() && chars[end] != ']' {
            end += 1;
        }
        if end == chars.len() {
            return Err(GlobError::UnterminatedClass);
        }
        if end == start {
            return Err(GlobError::EmptyClass);
        }
        validate_class(&chars[start..end])?;
        index = end + 1;
    }
    Ok(())
}

fn validate_class(class: &[char]) -> Result<(), GlobError> {
    let mut index = 0;
    while index < class.len() {
        if index + 2 < class.len() && class[index + 1] == '-' {
            if class[index] > class[index + 2] {
                return Err(GlobError::InvalidRange);
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    Ok(())
}

fn matches_components(pattern: &[&str], candidate: &[&str]) -> bool {
    if pattern.is_empty() {
        return candidate.is_empty();
    }
    if pattern[0] == "**" {
        return matches_components(&pattern[1..], candidate)
            || (!candidate.is_empty() && matches_components(pattern, &candidate[1..]));
    }
    !candidate.is_empty()
        && matches_segment(pattern[0], candidate[0])
        && matches_components(&pattern[1..], &candidate[1..])
}

fn matches_segment(pattern: &str, candidate: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let candidate: Vec<char> = candidate.chars().collect();
    matches_segment_from(&pattern, 0, &candidate, 0)
}

fn matches_segment_from(pattern: &[char], p: usize, candidate: &[char], c: usize) -> bool {
    if p == pattern.len() {
        return c == candidate.len();
    }
    match pattern[p] {
        '*' => {
            matches_segment_from(pattern, p + 1, candidate, c)
                || (c < candidate.len() && matches_segment_from(pattern, p, candidate, c + 1))
        }
        '?' => c < candidate.len() && matches_segment_from(pattern, p + 1, candidate, c + 1),
        '[' => {
            let mut end = p + 1;
            while end < pattern.len() && pattern[end] != ']' {
                end += 1;
            }
            end < pattern.len()
                && c < candidate.len()
                && class_matches(&pattern[p + 1..end], candidate[c])
                && matches_segment_from(pattern, end + 1, candidate, c + 1)
        }
        literal => {
            c < candidate.len()
                && literal == candidate[c]
                && matches_segment_from(pattern, p + 1, candidate, c + 1)
        }
    }
}

fn class_matches(class: &[char], candidate: char) -> bool {
    let mut index = 0;
    while index < class.len() {
        if index + 2 < class.len() && class[index + 1] == '-' {
            if class[index] <= candidate && candidate <= class[index + 2] {
                return true;
            }
            index += 3;
        } else {
            if class[index] == candidate {
                return true;
            }
            index += 1;
        }
    }
    false
}
