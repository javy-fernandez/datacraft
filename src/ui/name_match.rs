//! Finds names by part of them, by the start of their words (`oi`: `order_items`) or with what
//! they belong to (`users.email`).

use std::ops::Range;

/// The quality of a match (0 is the best) and the bytes of the name it covers.
#[derive(Debug, PartialEq, Eq)]
pub struct Match {
    pub rank: u8,
    pub marks: Vec<Range<usize>>,
}

pub struct Query {
    whole: String,
    /// What the name belongs to, from outside in.
    parents: Vec<String>,
    name: String,
}

impl Query {
    pub fn new(text: &str) -> Self {
        let whole = text.trim().to_lowercase();
        let mut parts: Vec<String> = (whole.split(|c: char| c == '.' || c.is_whitespace()))
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect();
        // `users.` lists what is in it.
        let name = if whole.ends_with('.') {
            String::new()
        } else {
            parts.pop().unwrap_or_default()
        };
        Self {
            whole,
            parents: parts,
            name,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.whole.is_empty()
    }

    /// Looks for the query in `name`, which belongs to `parents` (the closest one last).
    pub fn find(&self, name: &str, parents: &[&str]) -> Option<Match> {
        let lower = name.to_lowercase();
        if let Some(found) = find(name, &lower, &self.whole) {
            return Some(found);
        }
        if self.parents.is_empty() {
            return None;
        }
        let mut found = if self.name.is_empty() {
            Match {
                rank: 1,
                marks: Vec::new(),
            }
        } else {
            find(name, &lower, &self.name)?
        };
        let within = parents.iter().map(|p| p.to_lowercase());
        let within: Vec<String> = if self.name.is_empty() {
            within.collect()
        } else {
            within.chain([lower]).collect()
        };
        let all = (self.parents.iter()).all(|part| within.iter().any(|p| p.contains(part)));
        // `users.id` is about `users` before `app_users`.
        let closest = parents.last().map(|p| p.to_lowercase());
        if closest.as_ref() != self.parents.last() {
            found.rank += 1;
        }
        all.then_some(found)
    }
}

/// Whether a word starts at this byte: after a separator, or a capital after a small letter.
fn word_start(name: &str, at: usize) -> bool {
    let (Some(before), Some(c)) = (name[..at].chars().next_back(), name[at..].chars().next())
    else {
        return true;
    };
    !before.is_alphanumeric() || (before.is_lowercase() && c.is_uppercase())
}

fn find(name: &str, lower: &str, needle: &str) -> Option<Match> {
    // Most names stop here: any match has these letters in this order.
    let mut letters = lower.chars();
    let mut in_order = needle.chars().filter(|c| *c != '_');
    if needle.is_empty() || !in_order.all(|c| letters.any(|l| l == c)) {
        return None;
    }
    // Lowercase takes other bytes in a few alphabets: then nothing is marked.
    let same = name.len() == lower.len();
    let mark = |at: usize| {
        let range = at..at + needle.len();
        if same && name.get(range.clone()).is_some() {
            vec![range]
        } else {
            Vec::new()
        }
    };
    if lower.starts_with(needle) {
        return Some(Match {
            rank: u8::from(lower.len() != needle.len()),
            marks: mark(0),
        });
    }
    let shape = if same { name } else { lower };
    let word = (lower.match_indices(needle))
        .find(|(at, _)| shape.is_char_boundary(*at) && word_start(shape, *at));
    if let Some((at, _)) = word {
        return Some(Match {
            rank: 2,
            marks: mark(at),
        });
    }
    if let Some(at) = lower.find(needle) {
        return Some(Match {
            rank: 3,
            marks: mark(at),
        });
    }
    let marks = initials(shape, needle)?;
    Some(Match {
        rank: 4,
        marks: if same { marks } else { Vec::new() },
    })
}

/// `needle` as the first letters of words of `name`, in order.
fn initials(name: &str, needle: &str) -> Option<Vec<Range<usize>>> {
    // Spaces and dots part a name from what it belongs to.
    if !needle.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let needle: Vec<char> = needle.chars().filter(|c| *c != '_').collect();
    if needle.len() < 2 {
        return None;
    }
    let name: Vec<(usize, char, bool)> = (name.char_indices())
        .map(|(at, c)| {
            let small = c.to_lowercase().next().unwrap_or(c);
            (at, small, word_start(name, at))
        })
        .collect();
    // dead[i][j]: letters from i on aren't found with letter i at j.
    let mut dead = vec![false; needle.len() * name.len()];
    let mut path = Vec::with_capacity(needle.len());
    if !follow(&name, &needle, 0, &mut path, &mut dead) {
        return None;
    }
    let mut marks: Vec<Range<usize>> = Vec::new();
    for at in path {
        let (start, _, _) = name[at];
        let end = name.get(at + 1).map_or(start + 1, |(next, _, _)| *next);
        match marks.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => marks.push(start..end),
        }
    }
    Some(marks)
}

fn follow(
    name: &[(usize, char, bool)],
    needle: &[char],
    i: usize,
    path: &mut Vec<usize>,
    dead: &mut [bool],
) -> bool {
    let Some(&c) = needle.get(i) else {
        return true;
    };
    let next = path.last().map_or(0, |at| at + 1);
    for at in next..name.len() {
        let (_, letter, start) = name[at];
        // Each letter goes on with the word, or starts another one.
        let goes_on = i > 0 && at == next;
        if letter != c || !(start || goes_on) || dead[i * name.len() + at] {
            continue;
        }
        path.push(at);
        if follow(name, needle, i + 1, path, dead) {
            return true;
        }
        path.pop();
        dead[i * name.len() + at] = true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank(query: &str, name: &str, parents: &[&str]) -> Option<u8> {
        Query::new(query).find(name, parents).map(|m| m.rank)
    }

    #[test]
    fn better_matches_come_first() {
        assert_eq!(rank("orders", "Orders", &[]), Some(0));
        assert_eq!(rank("ord", "orders", &[]), Some(1));
        assert_eq!(rank("items", "order_items", &[]), Some(2));
        assert_eq!(rank("items", "orderItems", &[]), Some(2));
        assert_eq!(rank("tem", "order_items", &[]), Some(3));
        assert_eq!(rank("oi", "order_items", &[]), Some(4));
        assert_eq!(rank("ordit", "order_items", &[]), Some(4));
        assert_eq!(rank("oe", "order_items", &[]), None);
        assert_eq!(rank("new console", "New console", &[]), Some(0));
        assert_eq!(rank("", "orders", &[]), None);
    }

    #[test]
    fn a_name_is_found_with_what_it_belongs_to() {
        let users = ["shop", "public", "users"];
        assert_eq!(rank("users.id", "id", &users), Some(0));
        assert_eq!(
            rank("users id", "id", &["shop", "public", "app_users"]),
            Some(1)
        );
        assert_eq!(rank("orders.id", "id", &users), None);
        assert_eq!(rank("public.us", "users", &["shop", "public"]), Some(1));
        assert_eq!(rank("users.", "email", &users), Some(1));
        assert_eq!(rank("users.", "users", &["shop", "public"]), None);
        assert_eq!(rank("console new", "New console", &[]), Some(2));
    }

    #[test]
    fn marks_cover_the_letters_found() {
        let marks = |query: &str, name: &str| Query::new(query).find(name, &[]).unwrap().marks;
        assert_eq!(marks("oit", "order_items"), [0..1, 6..8]);
        assert_eq!(marks("țară", "cod_țară").first(), Some(&(4..10)));
        assert_eq!(marks("ORD", "orders").first(), Some(&(0..3)));
        // Lowercase of this capital is longer.
        assert!(marks("stan", "İstanbul_stan").is_empty());
        // No exponential search.
        let name = "a_".repeat(200);
        let query = format!("{}b", "a".repeat(100));
        assert!(Query::new(&query).find(&name, &[]).is_none());
    }
}
