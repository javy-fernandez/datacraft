//! Where in a statement the database found its error.

use super::*;
use std::ops::Range;

/// What the driver says about the place, besides the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// Characters before it.
    Character(usize),
    Byte(usize),
    /// Lines count from 1.
    Line(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// Bytes of the statement.
    pub range: Range<usize>,
    /// The error is about this very text; otherwise only its line, or the statement, is known.
    pub exact: bool,
}

impl Place {
    fn exact(range: Range<usize>) -> Self {
        Self { range, exact: true }
    }
}

/// Finds the text an error is about, by position or by the name in the message. An error about
/// data (a duplicate key) is at the start of the statement.
pub fn locate(driver: Driver, sql: &str, message: &str, at: Option<At>) -> Option<Place> {
    let tokens: Vec<Token> = Lexer::new(sql, Dialect::for_driver(driver))
        .filter(|t| {
            !matches!(
                t.kind,
                Kind::Whitespace | Kind::LineComment | Kind::BlockComment
            )
        })
        .collect();
    let text = Text { sql, tokens };
    let offset = match at {
        Some(At::Character(n)) => Some(byte_of(sql, n)),
        Some(At::Byte(n)) => Some(n),
        _ => position_in_message(driver, sql, message),
    };
    if let Some(offset) = offset {
        return text.around(offset).map(Place::exact);
    }
    let line = match at {
        Some(At::Line(line)) => Some(line),
        _ => None,
    };
    if let Some(found) = text.near(message, line) {
        return Some(found);
    }
    if let Some(found) = text.named(message, line) {
        return Some(Place::exact(found));
    }
    let start = line.map_or(0, |line| line_range(sql, line).start);
    let first = (text.tokens.iter())
        .find(|t| t.start >= start)
        .or(text.tokens.first())?;
    Some(Place {
        range: first.start..first.end,
        exact: false,
    })
}

fn byte_of(sql: &str, characters: usize) -> usize {
    (sql.char_indices().nth(characters)).map_or(sql.len(), |(byte, _)| byte)
}

/// A line without its line break; the last one if there are fewer.
fn line_range(sql: &str, line: usize) -> Range<usize> {
    let mut start = 0;
    for (i, text) in sql.split('\n').enumerate() {
        let end = start + text.len();
        if i + 1 == line || end == sql.len() {
            return start..end;
        }
        start = end + 1;
    }
    start..sql.len()
}

fn line_column(sql: &str, line: usize, characters: usize) -> usize {
    let range = line_range(sql, line);
    range.start + byte_of(&sql[range], characters)
}

/// The number after `label`.
fn number_after(message: &str, label: &str) -> Option<usize> {
    let rest = &message[message.find(label)? + label.len()..];
    let digits = rest.trim_start();
    let end = (digits.find(|c: char| !c.is_ascii_digit())).unwrap_or(digits.len());
    digits[..end].parse().ok()
}

fn position_in_message(driver: Driver, sql: &str, message: &str) -> Option<usize> {
    match driver {
        // Syntax error: failed at position 8 ('FORM') (line 1, col 8): …
        Driver::ClickHouse => number_after(message, "failed at position")?.checked_sub(1),
        // syntax error line 1 at position 7 unexpected 'FORM'.
        Driver::Snowflake => {
            let line = number_after(message, "error line")?;
            Some(line_column(
                sql,
                line,
                number_after(message, "at position")?,
            ))
        }
        // sql syntax error: incorrect syntax near "FORM": line 1 col 10 (at pos 10)
        Driver::Hana => {
            let position = number_after(message, "(at pos")?.checked_sub(1)?;
            Some(byte_of(sql, position))
        }
        // Token unknown - line 1, column 10
        Driver::Firebird => {
            let at = message.rfind("line ")?;
            let line = number_after(&message[at..], "line")?;
            let column = number_after(&message[at..], "column")?.checked_sub(1)?;
            Some(line_column(sql, line, column))
        }
        Driver::DuckDb => under_caret(sql, message),
        _ => None,
    }
}

/// `LINE 2: …part of the line…` and, below, a caret under the place.
fn under_caret(sql: &str, message: &str) -> Option<usize> {
    let mut lines = message.lines();
    let (label, quoted) = lines.by_ref().find_map(|l| {
        let (label, quoted) = l.strip_prefix("LINE ")?.split_once(": ")?;
        Some((label, quoted))
    })?;
    let line: usize = label.parse().ok()?;
    let caret = lines.next()?.find('^')?;
    let within = caret.checked_sub("LINE ".len() + label.len() + ": ".len())?;
    let shown = quoted.trim_start_matches("...");
    let within = within.checked_sub(quoted.len() - shown.len())?;
    let shown = shown.trim_end_matches("...");
    let range = line_range(sql, line);
    let start = range.start + sql[range].find(shown)?;
    Some(start + within)
}

/// Text quoted in a message: `'users'`, `"users"` or `` `users` ``. An apostrophe within a word
/// (doesn't) quotes nothing.
fn quoted(message: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(open) = message[from..].find(['\'', '"', '`']).map(|i| from + i) {
        let quote = message.as_bytes()[open] as char;
        let start = open + 1;
        from = start;
        if message[..open].ends_with(char::is_alphanumeric) {
            continue;
        }
        let closes = |at: usize| !message[at + 1..].starts_with(char::is_alphanumeric);
        let mut ends = message[start..]
            .match_indices(quote)
            .map(|(i, _)| start + i);
        if let Some(end) = ends.find(|end| closes(*end)) {
            found.push(&message[start..end]);
            from = end + 1;
        }
    }
    found
}

struct Text<'a> {
    sql: &'a str,
    /// Without spaces and comments.
    tokens: Vec<Token>,
}

impl Text<'_> {
    /// The word at an offset with the names it is qualified with; the last one if the error is
    /// that the statement ends too early.
    fn around(&self, offset: usize) -> Option<Range<usize>> {
        let at = (self.tokens.iter())
            .position(|t| t.end > offset)
            .or(self.tokens.len().checked_sub(1))?;
        Some(self.qualified(at))
    }

    fn is_name(&self, at: usize) -> bool {
        (self.tokens.get(at)).is_some_and(|t| matches!(t.kind, Kind::Word | Kind::QuotedIdent))
    }

    fn is_dot(&self, at: usize) -> bool {
        (self.tokens.get(at)).is_some_and(|t| &self.sql[t.start..t.end] == ".")
    }

    fn qualified(&self, at: usize) -> Range<usize> {
        let mut last = at;
        while self.is_name(last) && self.is_dot(last + 1) && self.is_name(last + 2) {
            last += 2;
        }
        self.tokens[at].start..self.tokens[last].end
    }

    fn name(&self, at: usize) -> String {
        let token = &self.tokens[at];
        let text = &self.sql[token.start..token.end];
        text.trim_matches(['"', '`', '[', ']']).to_lowercase()
    }

    fn on_line(&self, line: Option<usize>, range: &Range<usize>) -> bool {
        line.is_none_or(|line| {
            let line = line_range(self.sql, line);
            line.start <= range.start && range.start <= line.end
        })
    }

    /// `near '…'` of MySQL, MariaDB and SQL Server.
    fn near(&self, message: &str, line: Option<usize>) -> Option<Place> {
        // MySQL quotes the statement from the error on, 80 characters at most.
        if let Some((_, rest)) = message.split_once("near '")
            && let Some((near, number)) = rest.rsplit_once("' at line ")
        {
            let line = number_after(number, "");
            let near = near.trim_end();
            if near.is_empty() {
                return self.around(self.sql.len()).map(Place::exact);
            }
            let end = self.sql.trim_end();
            let at = if end.ends_with(near) {
                end.len() - near.len()
            } else {
                let mut all = self.sql.match_indices(near).map(|(at, _)| at);
                all.find(|at| self.on_line(line, &(*at..*at)))
                    .or_else(|| self.sql.find(near))?
            };
            return self.around(at).map(Place::exact);
        }
        // SQLite, when it cannot give the place.
        if message.contains("incomplete input") {
            return self.around(self.sql.len()).map(Place::exact);
        }
        let start = (message.find("syntax near")).or_else(|| {
            message
                .find("near \"")
                .filter(|_| message.contains("syntax error"))
        })?;
        let near = &message[start..];
        let word = quoted(near).first()?.to_lowercase();
        let mut found = (self.tokens.iter())
            .map(|t| t.start..t.end)
            .filter(|r| self.on_line(line, r))
            .filter(|r| {
                self.sql[r.clone()].to_lowercase() == word || {
                    let text = &self.sql[r.clone()];
                    text.trim_matches(['"', '[', ']', '\'']).to_lowercase() == word
                }
            });
        let first = found.next()?;
        // Several commas on a line: which one is not known.
        Some(Place {
            exact: found.next().is_none(),
            range: first,
        })
    }

    /// The first name of the message that is in the statement.
    fn named(&self, message: &str, line: Option<usize>) -> Option<Range<usize>> {
        // The value of a duplicate key may read like a name of the statement.
        if message.contains("Duplicate entry") {
            return None;
        }
        // no such column: nme
        let after_colon = (message.strip_prefix("no such "))
            .and_then(|rest| rest.split_once(": "))
            .map(|(_, name)| name.trim());
        // FUNCTION shop.total does not exist
        let routine = (message
            .split_once("FUNCTION ")
            .or(message.split_once("PROCEDURE ")))
        .and_then(|(_, rest)| rest.split_once(" does not exist"))
        .map(|(name, _)| name);
        // After the column comes the clause it is in.
        let count = if message.contains("Unknown column") {
            1
        } else {
            usize::MAX
        };
        let from = self.clause(message);
        (after_colon.into_iter())
            .chain(routine)
            .chain(quoted(message).into_iter().take(count))
            .find_map(|name| {
                let parts: Vec<String> = (name.split('.'))
                    .map(|p| p.trim_matches(['"', '`', '[', ']']).to_lowercase())
                    .collect();
                (self.find_name(&parts, from, line))
                    .or_else(|| self.find_name(&parts, 0, line))
                    .or_else(|| self.find_name(&parts, 0, None))
            })
    }

    fn find_name(
        &self,
        parts: &[String],
        from: usize,
        line: Option<usize>,
    ) -> Option<Range<usize>> {
        let (last, owners) = parts.split_last()?;
        let mut found = (0..self.tokens.len())
            .filter(|&at| self.is_name(at) && self.name(at) == *last)
            .filter(|&at| self.tokens[at].start >= from)
            .filter(|&at| {
                let token = &self.tokens[at];
                self.on_line(line, &(token.start..token.end))
            });
        // `u.name` as it was written; a name alone is not a column of something else.
        let written = |at: usize| match owners.last() {
            Some(owner) => at >= 2 && self.is_dot(at - 1) && self.name(at - 2) == *owner,
            None => at == 0 || !self.is_dot(at - 1),
        };
        let candidates: Vec<usize> = found.by_ref().collect();
        let at = (candidates.iter())
            .copied()
            .find(|&at| written(at))
            .or(candidates.first().copied())?;
        let start = match owners.last() {
            Some(_) if written(at) => at - 2,
            _ => at,
        };
        Some(self.tokens[start].start..self.tokens[at].end)
    }

    /// Where the clause that MySQL and MariaDB name begins.
    fn clause(&self, message: &str) -> usize {
        // MariaDB used to write 'where clause' and now writes 'WHERE'.
        let clauses = [
            ("where clause", "'WHERE'", "where"),
            ("on clause", "'ON'", "on"),
            ("having clause", "'HAVING'", "having"),
            ("order clause", "'ORDER BY'", "order"),
            ("group statement", "'GROUP BY'", "group"),
        ];
        let named =
            (clauses.iter()).find(|(old, new, _)| message.contains(old) || message.contains(new));
        let Some((_, _, word)) = named else {
            return 0;
        };
        (self.tokens.iter())
            .find(|t| t.kind == Kind::Word && self.sql[t.start..t.end].eq_ignore_ascii_case(word))
            .map_or(0, |t| t.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text found, in brackets when only its line is known.
    fn found(driver: Driver, sql: &str, message: &str, at: Option<At>) -> String {
        let place = locate(driver, sql, message, at).unwrap();
        let text = &sql[place.range];
        if place.exact {
            text.into()
        } else {
            format!("[{text}]")
        }
    }

    #[test]
    fn positions_given_by_the_driver() {
        let sql = "SELECT 'ță', u.nme\nFROM users u WHERE";
        let at = |n| found(Driver::Postgres, sql, "", Some(At::Character(n)));
        assert_eq!(at(13), "u.nme");
        assert_eq!(at(sql.chars().count()), "WHERE");
        assert_eq!(at(900), "WHERE");
        let at = |n| found(Driver::Sqlite, sql, "", Some(At::Byte(n)));
        assert_eq!(at(sql.find("nme").unwrap()), "nme");
        assert_eq!(locate(Driver::Postgres, " -- nothing", "x", None), None);
    }

    #[test]
    fn positions_written_in_the_message() {
        let sql = "SELECT *\n  FORM users";
        for (driver, message) in [
            (
                Driver::ClickHouse,
                "Code 62 (SYNTAX_ERROR): Syntax error: failed at position 12 ('FORM') (line 2, col 3): FORM users.",
            ),
            (
                Driver::Snowflake,
                "SQL compilation error:\nsyntax error line 2 at position 2 unexpected 'FORM'.",
            ),
            (
                Driver::Hana,
                "[257] sql syntax error: incorrect syntax near \"FORM\": line 2 col 3 (at pos 12)",
            ),
            (
                Driver::Firebird,
                "Dynamic SQL Error\nSQL error code = -104\nToken unknown - line 2, column 3\nFORM",
            ),
            (
                Driver::DuckDb,
                "Parser Error: syntax error at or near \"FORM\"\n\nLINE 2:   FORM users\n          ^",
            ),
            (
                Driver::DuckDb,
                "Parser Error: syntax error\n\nLINE 2: ...FORM use...\n           ^",
            ),
        ] {
            assert_eq!(found(driver, sql, message, None), "FORM", "{message}");
        }
    }

    #[test]
    fn mysql_quotes_the_rest_of_the_statement() {
        let near = |sql: &str, near: &str, line: usize| {
            let message = format!(
                "Error 1064 (SQLSTATE 42000): You have an error in your SQL syntax; check the manual that corresponds to your MariaDB server version for the right syntax to use near '{near}' at line {line}"
            );
            found(Driver::MariaDb, sql, &message, None)
        };
        assert_eq!(near("SELECT * FORM users", "FORM users", 1), "FORM");
        assert_eq!(near("SELECT * FROM", "", 1), "FROM");
        let sql = "SELECT 'it''s' x\nWHERE 'a' = 1 ORDER";
        assert_eq!(near(sql, "WHERE 'a' = 1 ORDER", 2), "WHERE");
        let long = "SELECT a,,b\nFROM t WHERE x = 1 AND a,,b IN (SELECT 1)";
        assert_eq!(near(long, ",b\nFROM t", 1), ",");
    }

    #[test]
    fn names_in_the_message() {
        let my = |sql: &str, message: &str| found(Driver::MySql, sql, message, None);
        let sql =
            "SELECT u.id, nme, 'nme' FROM users u JOIN ordres o ON o.id = u.id WHERE u.nme = 1";
        assert_eq!(
            my(sql, "Error 1054: Unknown column 'nme' in 'field list'"),
            "nme"
        );
        let place = locate(
            Driver::MySql,
            sql,
            "Error 1054: Unknown column 'u.nme' in 'where clause'",
            None,
        );
        let start = sql.find("u.nme").unwrap();
        assert_eq!(place, Some(Place::exact(start..start + 5)));
        let sql = "SELECT nme FROM t WHERE nme = 1";
        for clause in ["where clause", "WHERE"] {
            let message = format!("Error 1054: Unknown column 'nme' in '{clause}'");
            let place = locate(Driver::MariaDb, sql, &message, None);
            assert_eq!(place, Some(Place::exact(24..27)));
        }
        let sql = "SELECT 1 FROM users JOIN ordres";
        assert_eq!(
            my(sql, "Error 1146: Table 'shop.ordres' doesn't exist"),
            "ordres"
        );
        assert_eq!(
            my(sql, "Error 1062: Duplicate entry '7' for key 'PRIMARY'"),
            "[SELECT]"
        );
        assert_eq!(
            found(
                Driver::Sqlite,
                "SELECT 1 FROM usrs",
                "no such table: usrs",
                None
            ),
            "usrs"
        );
        let lite = |message: &str| found(Driver::Sqlite, "SELECT * FORM t WHERE", message, None);
        assert_eq!(
            lite("near \"FORM\": syntax error in SELECT * FORM t WHERE"),
            "FORM"
        );
        assert_eq!(lite("incomplete input"), "WHERE");
        assert_eq!(
            my(
                "SELECT id FROM t",
                "Error 1062: Duplicate entry 'id' for key 'x'"
            ),
            "[SELECT]"
        );
        assert_eq!(quoted("doesn't 'a b' \"c\" `d`"), ["a b", "c", "d"]);
    }

    #[test]
    fn sql_server_gives_the_line() {
        let sql = "SELECT id, name\nFROM [dbo].[usrs]\nWHERE a = 1, b = 2, c = 3";
        let ms = |message: &str, line| found(Driver::MsSql, sql, message, Some(At::Line(line)));
        assert_eq!(
            ms("Error 208: Invalid object name 'dbo.usrs'.", 1),
            "[dbo].[usrs]"
        );
        assert_eq!(ms("Error 207: Invalid column name 'name'.", 1), "name");
        assert_eq!(ms("Error 102: Incorrect syntax near 'b'.", 3), "b");
        assert_eq!(ms("Error 102: Incorrect syntax near ','.", 3), "[,]");
        assert_eq!(
            ms("Error 156: Incorrect syntax near the keyword 'WHERE'.", 3),
            "WHERE"
        );
        assert_eq!(
            ms("Error 8134: Divide by zero error encountered.", 2),
            "[FROM]"
        );
    }
}
