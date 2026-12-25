//! Where the keys of a command are for it.

use super::sequence::KeymapError;
use std::str::FromStr;

/// What the views around the one with focus say of themselves with
/// [`key_context`](crate::EventExt::key_context), from the outside in: the words of each.
pub(crate) type Path = [Vec<String>];

/// Where a binding is for its command: by the words that the views around the one with focus have, which
/// [`key_context`](crate::EventExt::key_context) gives them.
///
/// It is read from text. A word fits a view that has it. `a && b` fits a view that has both, `a || b` one that has either,
/// and `!a` one that has it neither itself nor around it. `a > b` fits a view that has `b` inside of one that has `a`,
/// however deep. `(` and `)` group: `Editor > (file || page) && !readonly`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyContext(Term);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Term {
    Word(String),
    Not(Box<Term>),
    Both(Box<Term>, Box<Term>),
    Either(Box<Term>, Box<Term>),
    /// The second one inside of the first one.
    Inside(Box<Term>, Box<Term>),
}

impl KeyContext {
    /// How many of the views of `path` are around the innermost one that it fits, with that one. None where it fits
    /// none.
    pub(crate) fn depth(&self, path: &Path) -> Option<usize> {
        self.0.depth(path)
    }
}

impl Term {
    fn depth(&self, path: &Path) -> Option<usize> {
        (1..=path.len())
            .rev()
            .find(|depth| self.fits(&path[..*depth]))
    }

    /// Whether it fits the innermost view of `path`.
    fn fits(&self, path: &Path) -> bool {
        match self {
            Self::Word(word) => path.last().is_some_and(|words| words.contains(word)),
            Self::Not(term) => term.depth(path).is_none(),
            Self::Both(one, other) => one.fits(path) && other.fits(path),
            Self::Either(one, other) => one.fits(path) || other.fits(path),
            Self::Inside(outer, inner) => {
                let around = path.split_last().map_or(path, |(_, around)| around);

                inner.fits(path) && outer.depth(around).is_some()
            }
        }
    }
}

fn is_of_a_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

fn tokens(text: &str) -> Result<Vec<&str>, KeymapError> {
    let mut tokens = Vec::new();
    let mut rest = text.trim_start();

    while let Some(first) = rest.chars().next() {
        let length = if rest.starts_with("&&") || rest.starts_with("||") {
            2
        } else if "!()>".contains(first) {
            1
        } else {
            rest.find(|c| !is_of_a_word(c)).unwrap_or(rest.len())
        };

        if length == 0 {
            return Err(KeymapError(format!("“{first}” means nothing in “{text}”")));
        }

        if tokens.len() == MOST_TOKENS {
            return Err(KeymapError(format!(
                "There are more than {MOST_TOKENS} words and signs"
            )));
        }

        let (token, after) = rest.split_at(length);

        tokens.push(token);
        rest = after.trim_start();
    }

    Ok(tokens)
}

/// The most words and signs that a context has, and how deep `!` and `(` can be in each other. It is read from what people
/// write, and what is asked of a term at every key is asked of all that is in it, for each view that is around.
const MOST_TOKENS: usize = 64;
const DEEPEST: usize = 8;

struct Reader<'a> {
    tokens: Vec<&'a str>,
    at: usize,
    deep: usize,
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> Option<&'a str> {
        let token = self.tokens.get(self.at).copied();

        self.at += 1;

        token
    }

    fn takes(&mut self, token: &str) -> bool {
        let is = self.tokens.get(self.at) == Some(&token);

        self.at += usize::from(is);

        is
    }

    /// Terms with `between` between them, each of which `read` reads.
    fn joined(
        &mut self,
        between: &str,
        read: fn(&mut Self) -> Result<Term, KeymapError>,
        join: fn(Box<Term>, Box<Term>) -> Term,
    ) -> Result<Term, KeymapError> {
        let mut term = read(self)?;

        while self.takes(between) {
            term = join(Box::new(term), Box::new(read(self)?));
        }

        Ok(term)
    }

    fn inside(&mut self) -> Result<Term, KeymapError> {
        self.joined(">", Self::either, Term::Inside)
    }

    fn either(&mut self) -> Result<Term, KeymapError> {
        self.joined("||", Self::both, Term::Either)
    }

    fn both(&mut self) -> Result<Term, KeymapError> {
        self.joined("&&", Self::one, Term::Both)
    }

    /// Reads with `read` what is in a `!` or a `(`.
    fn deeper(
        &mut self,
        read: fn(&mut Self) -> Result<Term, KeymapError>,
    ) -> Result<Term, KeymapError> {
        if self.deep == DEEPEST {
            return Err(KeymapError(format!(
                "More than {DEEPEST} of “!” and “(” are in each other"
            )));
        }

        self.deep += 1;

        let term = read(self)?;

        self.deep -= 1;

        Ok(term)
    }

    fn one(&mut self) -> Result<Term, KeymapError> {
        if self.takes("!") {
            return Ok(Term::Not(Box::new(self.deeper(Self::one)?)));
        }

        if self.takes("(") {
            let term = self.deeper(Self::inside)?;

            return if self.takes(")") {
                Ok(term)
            } else {
                Err(KeymapError("A “)” is missing".to_owned()))
            };
        }

        match self.next() {
            Some(word) if word.starts_with(is_of_a_word) => Ok(Term::Word(word.to_owned())),
            Some(token) => Err(KeymapError(format!("A word is expected before “{token}”"))),
            None => Err(KeymapError("A word is expected at the end".to_owned())),
        }
    }
}

impl FromStr for KeyContext {
    type Err = KeymapError;

    fn from_str(text: &str) -> Result<Self, KeymapError> {
        let mut reader = Reader {
            tokens: tokens(text)?,
            at: 0,
            deep: 0,
        };
        let term = reader.inside()?;

        match reader.next() {
            None => Ok(Self(term)),
            Some(token) => Err(KeymapError(format!(
                "“{token}” is not expected in “{text}”"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn depth(context: &str, views: &[&str]) -> Option<usize> {
        let path: Vec<Vec<String>> = views
            .iter()
            .map(|words| words.split_whitespace().map(str::to_owned).collect())
            .collect();

        context.parse::<KeyContext>().unwrap().depth(&path)
    }

    const TERMINAL: [&str; 3] = ["Window Editor", "Pane Bottom", "terminal"];
    const FILE: [&str; 3] = ["Window Editor", "Work", "file"];

    #[test]
    fn a_context_is_as_deep_as_the_innermost_view_that_it_fits() {
        assert_eq!(depth("Editor", &TERMINAL), Some(1));
        assert_eq!(depth("Pane", &TERMINAL), Some(2));
        assert_eq!(depth("Pane && Bottom", &TERMINAL), Some(2));
        assert_eq!(depth("Pane && Right", &TERMINAL), None);
        assert_eq!(depth("terminal || file", &FILE), Some(3));
        assert_eq!(depth("file", &["file", "file"]), Some(2));
    }

    #[test]
    fn a_view_inside_of_another_is_found_however_deep_it_is() {
        assert_eq!(depth("Pane > terminal", &TERMINAL), Some(3));
        assert_eq!(depth("Editor > terminal", &TERMINAL), Some(3));
        assert_eq!(depth("Editor > Pane > terminal", &TERMINAL), Some(3));
        assert_eq!(depth("Team > terminal", &TERMINAL), None);
        assert_eq!(depth("Pane > Editor", &TERMINAL), None);
        assert_eq!(depth("Pane > terminal", &FILE), None);
    }

    #[test]
    fn what_a_context_excludes_is_nowhere_around_either() {
        assert_eq!(depth("Pane > !terminal", &TERMINAL), None);
        assert_eq!(depth("Editor > !Pane", &TERMINAL), None);
        assert_eq!(depth("Editor > !Pane", &FILE), Some(3));
        assert_eq!(depth("!(Pane || Sidebar) && file", &FILE), Some(3));
    }

    #[test]
    fn a_context_can_be_only_so_long_and_so_deep() {
        let long = |words| vec!["a"; words].join(" && ");
        let deep = |times| format!("{}a{}", "!(".repeat(times), ")".repeat(times));

        assert!(long(32).parse::<KeyContext>().is_ok());
        assert!(long(33).parse::<KeyContext>().is_err());
        assert!(long(100_000).parse::<KeyContext>().is_err());
        assert!(deep(4).parse::<KeyContext>().is_ok());
        assert!(deep(5).parse::<KeyContext>().is_err());
        // Those beside each other are not in each other.
        assert!(vec!["!a"; 20].join(" || ").parse::<KeyContext>().is_ok());
    }

    #[test]
    fn a_context_that_says_nothing_is_refused() {
        for wrong in [
            "",
            "Pane >",
            "Pane &&",
            "(Pane",
            "Pane file",
            "Pane & file",
            "> file",
            "Pane)",
        ] {
            assert!(wrong.parse::<KeyContext>().is_err(), "{wrong}");
        }
    }
}
