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
    let mut p = 0;
    let mut c = 0;
    let mut last_globstar = None;
    let mut globstar_candidate_start = 0;

    while c < candidate.len() {
        if p < pattern.len() && pattern[p] == "**" {
            last_globstar = Some(p);
            globstar_candidate_start = c;
            p += 1;
            continue;
        }
        if p < pattern.len() && matches_segment(pattern[p], candidate[c]) {
            p += 1;
            c += 1;
            continue;
        }
        if let Some(gs) = last_globstar {
            if globstar_candidate_start >= candidate.len() {
                return false;
            }
            globstar_candidate_start += 1;
            c = globstar_candidate_start;
            p = gs + 1;
            continue;
        }
        return false;
    }

    while p < pattern.len() && pattern[p] == "**" {
        p += 1;
    }
    p == pattern.len()
}

fn matches_segment(pattern: &str, candidate: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let candidate: Vec<char> = candidate.chars().collect();
    let mut p = 0;
    let mut c = 0;
    let mut last_star = None;
    let mut star_candidate_start = 0;

    while c < candidate.len() {
        if p < pattern.len() && pattern[p] == '*' {
            last_star = Some(p);
            star_candidate_start = c;
            p += 1;
            continue;
        }
        if let Some(next_p) = match_single_token(&pattern, p, candidate[c]) {
            p = next_p;
            c += 1;
            continue;
        }
        if let Some(sp) = last_star {
            if star_candidate_start >= candidate.len() {
                return false;
            }
            star_candidate_start += 1;
            c = star_candidate_start;
            p = sp + 1;
            continue;
        }
        return false;
    }

    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

fn match_single_token(pattern: &[char], p: usize, candidate: char) -> Option<usize> {
    if p >= pattern.len() {
        return None;
    }
    match pattern[p] {
        '?' => Some(p + 1),
        '[' => {
            let mut end = p + 1;
            while end < pattern.len() && pattern[end] != ']' {
                end += 1;
            }
            (end < pattern.len() && class_matches(&pattern[p + 1..end], candidate))
                .then_some(end + 1)
        }
        literal if literal == candidate => Some(p + 1),
        _ => None,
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
