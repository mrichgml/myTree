//! Filespecs: wildcard patterns such as `*.log` or `*.rs;*.toml` used to
//! filter the file list and to tag files in bulk.

/// One or more wildcard patterns separated by `;` or spaces. `*` matches any
/// run of characters and `?` matches exactly one. Matching ignores case, so
/// behaviour is the same on case-insensitive (Windows, macOS) and
/// case-sensitive (Linux) filesystems.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filespec {
    patterns: Vec<Vec<char>>,
}

impl Filespec {
    pub fn parse(spec: &str) -> Self {
        let patterns = spec
            .split(|c: char| c == ';' || c.is_whitespace())
            .filter(|p| !p.is_empty())
            .map(|p| p.chars().flat_map(char::to_lowercase).collect())
            .collect();
        Self { patterns }
    }

    /// Matches everything.
    pub fn all() -> Self {
        Self::parse("*")
    }

    pub fn is_all(&self) -> bool {
        self.patterns.is_empty() || self.patterns.iter().any(|p| p.iter().all(|&c| c == '*'))
    }

    pub fn matches(&self, name: &str) -> bool {
        if self.is_all() {
            return true;
        }
        let name: Vec<char> = name.chars().flat_map(char::to_lowercase).collect();
        self.patterns.iter().any(|p| wildcard(p, &name))
    }
}

/// Iterative wildcard match with single-star backtracking: linear in
/// practice, no recursion blow-up on patterns like `*a*a*a*b`.
fn wildcard(pat: &[char], text: &[char]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pat.len() && (pat[p] == '?' || pat[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pat.len() && pat[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((sp, st)) = star {
            p = sp + 1;
            t = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    pat[p..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basics() {
        let f = Filespec::parse("*.log");
        assert!(f.matches("app.log"));
        assert!(f.matches("APP.LOG"));
        assert!(!f.matches("app.log.1"));
        assert!(!f.matches("log"));
    }

    #[test]
    fn multiple_patterns_and_question_mark() {
        let f = Filespec::parse("*.rs; *.toml  data?.csv");
        assert!(f.matches("main.rs"));
        assert!(f.matches("Cargo.toml"));
        assert!(f.matches("data1.csv"));
        assert!(!f.matches("data12.csv"));
    }

    #[test]
    fn unicode_and_all() {
        assert!(Filespec::parse("日本*").matches("日本語.txt"));
        assert!(Filespec::parse("ÉTÉ*").matches("été.jpg"));
        assert!(Filespec::parse("").is_all());
        assert!(Filespec::all().matches("anything"));
    }

    #[test]
    fn pathological_pattern_is_fast() {
        let f = Filespec::parse("*a*a*a*a*a*a*a*b");
        assert!(!f.matches(&"a".repeat(5000)));
    }
}
