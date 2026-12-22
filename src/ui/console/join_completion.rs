//! Joins offered after JOIN and conditions after ON: from the declared foreign keys and, where
//! there are none, from the names of the columns.

use super::is_ident_char;
use crate::db::fk_nav::TableKeys;
use crate::db::{Driver, SchemaInfo, TableInfo};
use crate::sql::navigation::{Identifier, TableUse, table_uses};
use crate::sql::{self, TokenClass};
use std::ops::Range;
use std::sync::Arc;

/// Joins listed at most, for the tables to stay near.
const LISTED: usize = 20;

/// A table's schema and name.
pub type TableName = (String, String);

/// The keys of the tables around the caret, as far as they are read.
pub type Keys = Vec<(TableName, Arc<TableKeys>)>;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Join {
    pub text: String,
    /// From a foreign key, not from the names of the columns.
    pub declared: bool,
}

/// The statement around a byte of the script, with what is being typed at its end.
pub(super) fn statement_around(script: &str, at: usize, driver: Driver) -> Range<usize> {
    let statements = sql::split_statements(script, driver);
    let next = statements.partition_point(|s| s.start < at);
    let end = statements.get(next).map_or(script.len(), |s| s.start);
    let Some(statement) = next.checked_sub(1).map(|i| &statements[i]) else {
        return at..end;
    };
    // After its semicolon starts another one.
    if at > statement.end && script[statement.end..at].contains(';') {
        return at..end;
    }
    statement.start..end
}

/// The innermost query around a byte: a subquery, or one side of a UNION.
fn query_around(statement: &str, at: usize, driver: Driver) -> Range<usize> {
    let tokens: Vec<_> = sql::tokens(statement, driver)
        .into_iter()
        .filter(|(kind, _)| *kind != TokenClass::Blank)
        .collect();
    let word = |i: usize, words: &[&str]| {
        (tokens.get(i)).is_some_and(|(kind, r)| {
            *kind == TokenClass::Word
                && (words.iter()).any(|w| statement[r.clone()].eq_ignore_ascii_case(w))
        })
    };
    // Queries open at the token: where each starts, and whether it is one or just parentheses.
    let mut open = vec![(0, true)];
    let mut end = statement.len();
    let mut inside = None;
    for (i, (_, range)) in tokens.iter().enumerate() {
        if inside.is_none() && range.start >= at {
            inside = Some(open.iter().filter(|(_, query)| *query).count());
        }
        let queries = open.iter().filter(|(_, query)| *query).count();
        match &statement[range.clone()] {
            "(" => open.push((range.end, word(i + 1, &["select", "with"]))),
            ")" if open.len() > 1 => {
                let (_, query) = open[open.len() - 1];
                if query && inside == Some(queries) {
                    end = range.start;
                    break;
                }
                if inside.is_none_or(|n| n < queries) || !query {
                    open.pop();
                }
            }
            _ if open.last().is_some_and(|(_, query)| *query)
                && word(i, &["union", "intersect", "except", "minus"]) =>
            {
                if inside == Some(queries) {
                    end = range.start;
                    break;
                }
                if inside.is_none()
                    && let Some(last) = open.last_mut()
                {
                    last.0 = range.end;
                }
            }
            _ => {}
        }
    }
    let count = inside.unwrap_or_else(|| open.iter().filter(|(_, query)| *query).count());
    let start = (open.iter().filter(|(_, query)| *query))
        .nth(count - 1)
        .map_or(0, |(start, _)| *start);
    start..end.max(start)
}

/// What can be completed at the caret.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// After JOIN: a table and its condition.
    Table,
    /// After ON: the condition.
    Condition,
}

/// Where a join is being written: the tables of its query, in bytes of it.
pub(super) struct Spot {
    place: Place,
    /// Before the caret, the last one being the joined table after ON.
    uses: Vec<TableUse>,
}

/// `start`: the byte where the word being completed starts, `end` where it ends.
pub(super) fn spot(script: &str, start: usize, end: usize, driver: Driver) -> Option<Spot> {
    let statement = statement_around(script, start, driver);
    let text = &script[statement.clone()];
    let query = query_around(text, start - statement.start, driver);
    let text = &text[query.clone()];
    let offset = statement.start + query.start;
    let (start, end) = (start.checked_sub(offset)?, end.checked_sub(offset)?);
    let tokens: Vec<_> = sql::tokens(text, driver)
        .into_iter()
        .filter(|(kind, _)| *kind != TokenClass::Blank)
        .collect();
    let before = tokens.partition_point(|(_, r)| r.end <= start);
    let after = tokens.partition_point(|(_, r)| r.start < end);
    let is = |i: Option<usize>, words: &[&str]| {
        (i.and_then(|i| tokens.get(i))).is_some_and(|(kind, r)| {
            *kind == TokenClass::Word
                && (words.iter()).any(|w| text[r.clone()].eq_ignore_ascii_case(w))
        })
    };
    let last = before.checked_sub(1);
    let place = if is(last, &["join"]) {
        if is(before.checked_sub(2), &["cross", "natural"]) {
            return None;
        }
        Place::Table
    } else if is(last, &["on"]) {
        Place::Condition
    } else {
        return None;
    };
    // An alias or a condition is there already.
    if let Some((kind, r)) = tokens.get(after) {
        let follows = &text[r.clone()];
        let clause = *kind == TokenClass::Word
            && sql::is_keyword(follows)
            && !is(Some(after), &["on", "using", "as", "not", "exists"]);
        if !clause && follows != ")" && follows != ";" {
            return None;
        }
    }
    let characters = text[..start].chars().count();
    let mut uses = table_uses(text, driver);
    uses.retain(|u| u.declaration < characters);
    (uses.len() > usize::from(place == Place::Condition)).then_some(Spot { place, uses })
}

/// A table of the query and how its columns are written.
struct Used<'a> {
    schema: &'a str,
    table: &'a TableInfo,
    owner: String,
    aliased: bool,
    qualified: bool,
}

fn find<'a>(schemas: &'a [SchemaInfo], parts: &[Identifier]) -> Option<(&'a str, &'a TableInfo)> {
    let (name, owners) = parts.split_last()?;
    let mut found = (schemas.iter())
        .filter(|s| owners.last().is_none_or(|o| o.matches(&s.name)))
        .filter_map(|s| {
            Some((
                s.name.as_str(),
                s.tables.iter().find(|t| name.matches(&t.name))?,
            ))
        });
    let first = found.next()?;
    // The schemas a name without one is searched in.
    let usual = |schema: &str| matches!(schema, "public" | "dbo" | "main");
    if usual(first.0) {
        return Some(first);
    }
    Some(found.find(|(schema, _)| usual(schema)).unwrap_or(first))
}

impl Spot {
    fn used<'a>(&self, schemas: &'a [SchemaInfo], driver: Driver) -> Vec<Used<'a>> {
        (self.uses.iter())
            .filter_map(|u| {
                let (schema, table) = find(schemas, &u.parts)?;
                let written = |i: &Identifier| {
                    if i.quoted {
                        driver.quote_ident(&i.name)
                    } else {
                        i.name.clone()
                    }
                };
                Some(Used {
                    schema,
                    table,
                    owner: written(u.alias.as_ref().or(u.parts.last())?),
                    aliased: u.alias.is_some(),
                    qualified: u.parts.len() > 1,
                })
            })
            .collect()
    }

    /// The tables whose keys are needed.
    pub fn tables(&self, schemas: &[SchemaInfo], driver: Driver) -> Vec<TableName> {
        let mut names: Vec<TableName> = (self.used(schemas, driver).iter())
            .map(|u| (u.schema.to_owned(), u.table.name.clone()))
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// The likely ones first.
    pub fn joins(
        &self,
        schemas: &[SchemaInfo],
        keys: &Keys,
        driver: Driver,
        on: &str,
        prefix: &str,
    ) -> Vec<Join> {
        let used = self.used(schemas, driver);
        let mut out: Vec<Join> = Vec::new();
        let mut add = |text: String, declared| {
            if out.len() < LISTED && !out.iter().any(|j| j.text == text) {
                out.push(Join { text, declared });
            }
        };
        if self.place == Place::Condition {
            // The table just joined may be a subquery, whose columns are not known.
            let joined = (self.uses.last()).and_then(|u| find(schemas, &u.parts));
            let (Some((joined, others)), Some(_)) = (used.split_last(), joined) else {
                return out;
            };
            for declared in [true, false] {
                for other in others.iter().rev() {
                    for pairs in links(joined, other, keys, declared) {
                        let text = condition(driver, &joined.owner, &other.owner, &pairs);
                        if super::matches_prefix(&text, prefix) {
                            add(text, declared);
                        }
                    }
                }
            }
            return out;
        }
        let aliased = used.iter().any(|u| u.aliased);
        for declared in [true, false] {
            // The table joined last is the likeliest to be followed.
            for other in used.iter().rev() {
                let mut candidates: Vec<(&str, &TableInfo)> = if declared {
                    let keys = keys_of(keys, other);
                    (keys.into_iter())
                        .flat_map(|k| {
                            let parents = k.outgoing.iter().map(|k| (&k.ref_schema, &k.ref_table));
                            parents.chain(k.incoming.iter().map(|k| (&k.schema, &k.table)))
                        })
                        .filter_map(|(schema, table)| {
                            let schema = schemas.iter().find(|s| s.name == *schema)?;
                            let table = schema.tables.iter().find(|t| t.name == *table)?;
                            Some((schema.name.as_str(), table))
                        })
                        .collect()
                } else {
                    (schemas.iter().filter(|s| s.name == other.schema))
                        .flat_map(|s| s.tables.iter().map(|t| (s.name.as_str(), t)))
                        .collect()
                };
                candidates.retain(|(_, t)| super::matches_prefix(&t.name, prefix));
                for (schema, table) in candidates {
                    let again = used.iter().any(|u| std::ptr::eq(u.table, table));
                    let written = name(driver, &table.name);
                    let alias = (aliased || again).then(|| alias(&table.name, &used));
                    let joined = Used {
                        schema,
                        table,
                        owner: alias.clone().unwrap_or_else(|| written.clone()),
                        aliased: alias.is_some(),
                        qualified: other.qualified || schema != other.schema,
                    };
                    for pairs in links(&joined, other, keys, declared) {
                        let mut text = String::new();
                        if joined.qualified {
                            text = name(driver, schema) + ".";
                        }
                        text += &written;
                        if let Some(alias) = &alias {
                            text = format!("{text} {alias}");
                        }
                        let condition = condition(driver, &joined.owner, &other.owner, &pairs);
                        add(format!("{text} {on} {condition}"), declared);
                    }
                }
            }
        }
        out
    }
}

fn keys_of<'a>(keys: &'a Keys, used: &Used) -> Option<&'a TableKeys> {
    (keys.iter())
        .find(|((schema, table), _)| schema == used.schema && *table == used.table.name)
        .map(|(_, keys)| &**keys)
}

type Pairs = Vec<(String, String)>;

/// The columns that join two tables, those of `a` first: one list for each way.
fn links(a: &Used, b: &Used, keys: &Keys, declared: bool) -> Vec<Pairs> {
    let pairs = |a: &[String], b: &[String]| -> Pairs {
        a.iter().cloned().zip(b.iter().cloned()).collect()
    };
    let is =
        |schema: &str, table: &str, used: &Used| schema == used.schema && table == used.table.name;
    let mut out = Vec::new();
    // The keys of either table have those between them.
    for keys in keys_of(keys, b).into_iter().chain(keys_of(keys, a)) {
        for k in keys.outgoing.iter().chain(&keys.incoming) {
            let child = (&k.schema, &k.table);
            let parent = (&k.ref_schema, &k.ref_table);
            if is(child.0, child.1, b) && is(parent.0, parent.1, a) {
                out.push(pairs(&k.ref_columns, &k.columns));
            }
            if is(child.0, child.1, a) && is(parent.0, parent.1, b) {
                out.push(pairs(&k.columns, &k.ref_columns));
            }
        }
    }
    let mut seen = Vec::new();
    out.retain(|p| !p.is_empty() && !seen.contains(p) && (seen.push(p.clone()), true).1);
    if declared {
        return out;
    }
    if !out.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    if let Some((child, parent)) = by_name(b.table, a.table) {
        found.push(vec![(parent, child)]);
    } else if let Some((child, parent)) = by_name(a.table, b.table) {
        found.push(vec![(child, parent)]);
    }
    found
}

/// A column that by its name holds the primary key of another table (`user_id`, `userId` or
/// `users_id` for `users.id`), and that key.
fn by_name(child: &TableInfo, parent: &TableInfo) -> Option<(String, String)> {
    if std::ptr::eq(child, parent) {
        return None;
    }
    let mut keys = parent.columns.iter().filter(|c| c.primary_key);
    let key = keys.next().filter(|_| keys.next().is_none())?;
    let plain = |name: &str| name.replace('_', "").to_lowercase();
    let wanted = plain(&key.name);
    let table = plain(&parent.name);
    let mut names = vec![table.clone()];
    for (plural, singular) in [("ies", "y"), ("es", ""), ("s", "")] {
        if let Some(stem) = table.strip_suffix(plural).filter(|s| s.len() > 1) {
            names.push(stem.to_owned() + singular);
        }
    }
    // `user_id` as the key of `users` itself.
    let own_name = names.iter().any(|n| wanted == format!("{n}id"));
    let column = child.columns.iter().find(|c| {
        // Most columns end otherwise; this runs for every table while typing.
        let ends = (c.name.len() >= key.name.len())
            && c.name.is_char_boundary(c.name.len() - key.name.len())
            && c.name[c.name.len() - key.name.len()..].eq_ignore_ascii_case(&key.name);
        ends && {
            let column = plain(&c.name);
            own_name && column == wanted
                || names
                    .iter()
                    .any(|n| column.strip_prefix(n.as_str()) == Some(wanted.as_str()))
        }
    })?;
    Some((column.name.clone(), key.name.clone()))
}

fn condition(driver: Driver, a: &str, b: &str, pairs: &Pairs) -> String {
    (pairs.iter())
        .map(|(x, y)| format!("{a}.{} = {b}.{}", name(driver, x), name(driver, y)))
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// Words that cannot be a name without quotes. Others of the language, such as `date` or
/// `name`, usually can.
const RESERVED: &[&str] = &[
    "all",
    "and",
    "as",
    "asc",
    "between",
    "by",
    "case",
    "check",
    "column",
    "create",
    "cross",
    "default",
    "delete",
    "desc",
    "distinct",
    "drop",
    "else",
    "end",
    "exists",
    "for",
    "foreign",
    "from",
    "full",
    "grant",
    "group",
    "having",
    "if",
    "in",
    "index",
    "inner",
    "insert",
    "into",
    "is",
    "join",
    "key",
    "keys",
    "left",
    "like",
    "limit",
    "natural",
    "not",
    "null",
    "of",
    "on",
    "or",
    "order",
    "outer",
    "primary",
    "references",
    "right",
    "rows",
    "select",
    "set",
    "table",
    "then",
    "to",
    "union",
    "unique",
    "update",
    "user",
    "using",
    "values",
    "when",
    "where",
    "with",
];

/// A name as it has to be written in a query.
pub(super) fn name(driver: Driver, name: &str) -> String {
    let plain = name.chars().all(is_ident_char)
        && !name.starts_with(|c: char| c.is_ascii_digit())
        // Without quotes PostgreSQL reads it in lowercase.
        && !(driver == Driver::Postgres && name.chars().any(char::is_uppercase))
        && !RESERVED.iter().any(|r| name.eq_ignore_ascii_case(r));
    if plain {
        name.to_owned()
    } else {
        driver.quote_ident(name)
    }
}

/// The initials of a table, free in the query: `order_items` is `oi`.
fn alias(table: &str, used: &[Used]) -> String {
    let mut initials = String::new();
    let mut previous = '_';
    for c in table.chars() {
        let starts = !previous.is_alphanumeric() || previous.is_lowercase() && c.is_uppercase();
        if starts && c.is_alphabetic() {
            initials.extend(c.to_lowercase());
        }
        previous = c;
    }
    if initials.is_empty() {
        initials.push('t');
    }
    let taken = |alias: &str| {
        RESERVED.contains(&alias)
            || sql::is_keyword(alias)
            || used.iter().any(|u| u.owner.eq_ignore_ascii_case(alias))
    };
    if !taken(&initials) {
        return initials;
    }
    (2..)
        .map(|n| format!("{initials}{n}"))
        .find(|alias| !taken(alias))
        .unwrap_or(initials)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::subset::ForeignKey;
    use crate::db::{ColumnInfo, ObjectKind};

    fn table(name: &str, columns: &[&str]) -> TableInfo {
        TableInfo {
            name: name.into(),
            kind: ObjectKind::Table,
            columns: (columns.iter())
                .map(|c| ColumnInfo {
                    name: c.trim_start_matches('*').into(),
                    data_type: "int".into(),
                    nullable: false,
                    primary_key: c.starts_with('*'),
                })
                .collect(),
        }
    }

    fn shop() -> Vec<SchemaInfo> {
        vec![SchemaInfo {
            name: "public".into(),
            tables: vec![
                table("users", &["*id", "name", "manager"]),
                table("orders", &["*id", "buyer", "shop_id"]),
                table("order_items", &["*order_id", "*line", "sku"]),
                table("shipments", &["*id", "order_id", "line"]),
                table("shops", &["*id"]),
                table("Audit", &["*id", "shop_id"]),
            ],
        }]
    }

    fn key(table: &str, columns: &[&str], to: &str, to_columns: &[&str]) -> ForeignKey {
        let list = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
        ForeignKey {
            schema: "public".into(),
            table: table.into(),
            columns: list(columns),
            ref_schema: "public".into(),
            ref_table: to.into(),
            ref_columns: list(to_columns),
        }
    }

    fn keys() -> Keys {
        let all = vec![
            key("orders", &["buyer"], "users", &["id"]),
            key("users", &["manager"], "users", &["id"]),
            key("order_items", &["order_id"], "orders", &["id"]),
            key(
                "shipments",
                &["order_id", "line"],
                "order_items",
                &["order_id", "line"],
            ),
        ];
        (shop()[0].tables.iter())
            .map(|t| {
                let keys = TableKeys::of(all.clone(), "public", &t.name);
                (("public".to_owned(), t.name.clone()), Arc::new(keys))
            })
            .collect()
    }

    /// What is offered at `|`; the ones by name end with `?`.
    fn offered(text: &str) -> Vec<String> {
        offered_for(Driver::Postgres, text, &shop())
    }

    fn offered_for(driver: Driver, text: &str, schemas: &[SchemaInfo]) -> Vec<String> {
        let end = text.find('|').unwrap();
        let script = text.replace('|', "");
        let start = script[..end]
            .rfind(|c| !is_ident_char(c))
            .map_or(0, |i| i + 1);
        let Some(spot) = spot(&script, start, end, driver) else {
            return Vec::new();
        };
        (spot
            .joins(schemas, &keys(), driver, "ON", &script[start..end])
            .into_iter())
        .map(|j| j.text + if j.declared { "" } else { "?" })
        .collect()
    }

    #[test]
    fn a_join_follows_the_keys_in_both_directions() {
        assert_eq!(
            offered("SELECT * FROM orders o LEFT JOIN |"),
            [
                "users u ON u.id = o.buyer",
                "order_items oi ON oi.order_id = o.id",
                "shipments s ON s.order_id = o.id?",
                "shops s ON s.id = o.shop_id?",
            ]
        );
        assert_eq!(
            offered("SELECT * FROM orders JOIN us|"),
            ["users ON users.id = orders.buyer"]
        );
        // Two columns, and the last table first.
        assert_eq!(
            offered("SELECT * FROM orders o JOIN order_items i ON i.order_id = o.id JOIN sh|")[0],
            "shipments s ON s.order_id = i.order_id AND s.line = i.line"
        );
    }

    #[test]
    fn a_table_joined_with_itself_gets_an_alias() {
        assert_eq!(
            offered("SELECT * FROM users JOIN users|"),
            [
                "users u ON u.id = users.manager",
                "users u ON u.manager = users.id"
            ]
        );
        assert_eq!(
            offered("SELECT * FROM users u JOIN users|")[0],
            "users u2 ON u2.id = u.manager"
        );
    }

    #[test]
    fn a_condition_joins_the_last_table_with_those_before() {
        assert_eq!(
            offered("SELECT * FROM orders o JOIN users u ON | WHERE o.id = 5"),
            ["u.id = o.buyer"]
        );
        assert_eq!(
            offered("select * from orders o join users u on u|"),
            ["u.id = o.buyer"]
        );
        assert_eq!(
            offered("SELECT * FROM orders o JOIN shops ON |"),
            ["shops.id = o.shop_id?"]
        );
        assert!(offered("SELECT * FROM shops s JOIN users u ON |").is_empty());
    }

    #[test]
    fn only_the_tables_of_the_same_query_count() {
        let sub = "SELECT * FROM shops WHERE id IN (SELECT 1 FROM orders o JOIN us|) ORDER BY 1";
        assert_eq!(offered(sub), ["users u ON u.id = o.buyer"]);
        assert_eq!(
            offered("SELECT f(1) FROM orders o JOIN (SELECT 1 FROM shops) x ON 1 = 1 JOIN us|"),
            ["users u ON u.id = o.buyer"]
        );
        assert_eq!(
            offered("SELECT * FROM shops; SELECT * FROM orders o JOIN us|\n;SELECT * FROM shops"),
            ["users u ON u.id = o.buyer"]
        );
        assert_eq!(
            offered("SELECT 1 FROM shops UNION SELECT 1 FROM orders o JOIN us| UNION SELECT 2"),
            ["users u ON u.id = o.buyer"]
        );
    }

    #[test]
    fn nothing_where_the_rest_is_written_or_is_not_a_join() {
        for text in [
            "SELECT * FROM orders o JOIN us| u ON u.id = 1",
            "SELECT * FROM orders o JOIN | ON 1 = 1",
            "SELECT * FROM orders o JOIN users u ON | u.id = 1",
            "SELECT * FROM orders o CROSS JOIN |",
            "SELECT * FROM orders o, |",
            "SELECT * FROM unknown x JOIN |",
            "SELECT * FROM orders o; JOIN |",
            "SELECT * FROM orders o JOIN (SELECT 1) x ON |",
            "|",
        ] {
            assert!(offered(text).is_empty(), "{text}: {:?}", offered(text));
        }
    }

    #[test]
    fn names_are_written_as_the_server_needs_them() {
        assert_eq!(
            offered("SELECT * FROM public.shops JOIN au|"),
            ["public.\"Audit\" ON \"Audit\".shop_id = shops.id?"]
        );
        assert_eq!(
            offered_for(Driver::MariaDb, "SELECT * FROM shops s JOIN au|", &shop()),
            ["Audit a ON a.shop_id = s.id?"]
        );
        assert_eq!(name(Driver::MariaDb, "order"), "`order`");
        assert_eq!(name(Driver::Postgres, "date"), "date");
        assert_eq!(alias("OrderRows", &[]), "or2");
    }
}
