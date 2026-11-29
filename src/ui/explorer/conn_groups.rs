//! Local groups of connections in the Database Explorer and its A–Z order (issue #80). Only how
//! the list looks: connection settings are never touched.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct ConnectionLayout {
    /// Group names in the order they were created.
    pub groups: Vec<String>,
    /// Connection id → its group.
    members: BTreeMap<u64, String>,
    /// Groups the user collapsed (they start expanded).
    collapsed: BTreeSet<String>,
    /// Connections and groups sorted by name instead of in saved order.
    pub sort_by_name: bool,
}

/// One row of the explorer's top level.
#[derive(Debug, PartialEq, Eq)]
pub enum Entry<'a> {
    /// A group and the indexes of its connections.
    Group(&'a str, Vec<usize>),
    /// The index of a connection without a group.
    Connection(usize),
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl ConnectionLayout {
    fn find(&self, name: &str) -> Option<usize> {
        self.groups.iter().position(|g| same(g, name))
    }

    /// Adds a group; false (and nothing changes) when the name is empty or already used.
    pub fn create(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || self.find(name).is_some() {
            return false;
        }
        self.groups.push(name.to_string());
        true
    }

    /// Renames a group, keeping its connections and whether it is collapsed; false when the new
    /// name is empty or another group's.
    pub fn rename(&mut self, old: &str, new: &str) -> bool {
        let new = new.trim();
        let Some(index) = self.find(old) else {
            return false;
        };
        if new.is_empty() || self.find(new).is_some_and(|i| i != index) {
            return false;
        }
        let old = std::mem::replace(&mut self.groups[index], new.to_string());
        for group in self.members.values_mut() {
            if *group == old {
                *group = new.to_string();
            }
        }
        if self.collapsed.remove(&old) {
            self.collapsed.insert(new.to_string());
        }
        true
    }

    /// Removes a group; its connections go back to the top level.
    pub fn delete(&mut self, name: &str) {
        if let Some(index) = self.find(name) {
            let name = self.groups.remove(index);
            self.members.retain(|_, g| *g != name);
            self.collapsed.remove(&name);
        }
    }

    pub fn group_of(&self, conn: u64) -> Option<&str> {
        self.members.get(&conn).map(String::as_str)
    }

    /// Moves a connection into a group (`None`: the top level).
    pub fn assign(&mut self, conn: u64, group: Option<&str>) {
        match group.and_then(|g| self.find(g)) {
            Some(index) => {
                self.members.insert(conn, self.groups[index].clone());
            }
            None => {
                self.members.remove(&conn);
            }
        }
    }

    pub fn is_collapsed(&self, group: &str) -> bool {
        self.collapsed.contains(group)
    }

    pub fn set_collapsed(&mut self, group: &str, collapsed: bool) {
        if collapsed {
            self.collapsed.insert(group.to_string());
        } else {
            self.collapsed.remove(group);
        }
    }

    /// Forgets deleted connections, and groups that no longer exist.
    pub fn retain_connections(&mut self, ids: &[u64]) {
        let groups = &self.groups;
        self.members
            .retain(|id, g| ids.contains(id) && groups.contains(g));
        self.collapsed.retain(|g| groups.contains(g));
    }

    /// The top level: the groups first (each with its connections), then the connections without
    /// a group. `names[i]` is connection `ids[i]`'s name; with `sort_by_name` groups and
    /// connections are sorted by name, ignoring case, otherwise they keep their saved order.
    pub fn arrange<'a>(&'a self, ids: &[u64], names: &[&str]) -> Vec<Entry<'a>> {
        let key = |s: &str| s.to_lowercase();
        let mut order: Vec<usize> = (0..ids.len()).collect();
        if self.sort_by_name {
            // Stable: equal names keep their saved order.
            order.sort_by_cached_key(|&i| key(names[i]));
        }
        let mut groups: Vec<&str> = self.groups.iter().map(String::as_str).collect();
        if self.sort_by_name {
            groups.sort_by_cached_key(|g| key(g));
        }
        let mut entries: Vec<Entry<'a>> = groups
            .into_iter()
            .map(|g| {
                let members = order
                    .iter()
                    .copied()
                    .filter(|&i| self.group_of(ids[i]) == Some(g))
                    .collect();
                Entry::Group(g, members)
            })
            .collect();
        entries.extend(
            order
                .into_iter()
                .filter(|&i| self.group_of(ids[i]).is_none())
                .map(Entry::Connection),
        );
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> ConnectionLayout {
        let mut l = ConnectionLayout::default();
        assert!(l.create("Staging"));
        assert!(l.create(" Production "));
        l
    }

    #[test]
    fn group_names_are_unique_and_not_empty() {
        let mut l = layout();
        assert_eq!(l.groups, ["Staging", "Production"]);
        assert!(!l.create("production"));
        assert!(!l.create("   "));
        assert!(!l.rename("Staging", "PRODUCTION"));
        assert!(!l.rename("Staging", ""));
        assert!(!l.rename("Missing", "Other"));
        // Changing only the case of its own name is allowed.
        assert!(l.rename("Staging", "STAGING"));
        assert_eq!(l.groups, ["STAGING", "Production"]);
    }

    #[test]
    fn rename_and_delete_keep_the_connections() {
        let mut l = layout();
        l.assign(1, Some("staging"));
        l.assign(2, Some("Staging"));
        l.assign(3, Some("Nope"));
        assert_eq!(l.group_of(1), Some("Staging"));
        assert_eq!(l.group_of(3), None);
        l.set_collapsed("Staging", true);

        assert!(l.rename("Staging", "Test"));
        assert_eq!(l.group_of(2), Some("Test"));
        assert!(l.is_collapsed("Test"));
        assert!(!l.is_collapsed("Staging"));

        l.delete("test");
        assert_eq!(l.groups, ["Production"]);
        assert_eq!(l.group_of(1), None);
        assert!(!l.is_collapsed("Test"));

        l.assign(1, Some("Production"));
        l.assign(1, None);
        assert_eq!(l.group_of(1), None);
    }

    #[test]
    fn deleted_connections_are_forgotten() {
        let mut l = layout();
        l.assign(1, Some("Staging"));
        l.assign(2, Some("Staging"));
        l.retain_connections(&[2]);
        assert_eq!(l.group_of(1), None);
        assert_eq!(l.group_of(2), Some("Staging"));
    }

    #[test]
    fn groups_first_then_ungrouped_in_saved_or_name_order() {
        let mut l = layout();
        let ids = [10, 11, 12, 13, 14];
        let names = ["zeta", "Alpha", "beta", "Gamma", "delta"];
        l.assign(10, Some("Production"));
        l.assign(12, Some("Production"));
        l.assign(13, Some("Staging"));
        assert_eq!(
            l.arrange(&ids, &names),
            [
                Entry::Group("Staging", vec![3]),
                Entry::Group("Production", vec![0, 2]),
                Entry::Connection(1),
                Entry::Connection(4),
            ]
        );
        l.sort_by_name = true;
        assert_eq!(
            l.arrange(&ids, &names),
            [
                Entry::Group("Production", vec![2, 0]),
                Entry::Group("Staging", vec![3]),
                Entry::Connection(1),
                Entry::Connection(4),
            ]
        );
        // An empty group still shows.
        l.assign(13, None);
        assert_eq!(l.arrange(&ids, &names)[1], Entry::Group("Staging", vec![]));
    }

    #[test]
    fn old_saved_state_without_groups_still_loads() {
        let l: ConnectionLayout = serde_json::from_str("{}").unwrap();
        assert_eq!(l, ConnectionLayout::default());
        let mut l = layout();
        l.assign(7, Some("Staging"));
        l.sort_by_name = true;
        let back: ConnectionLayout =
            serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
        assert_eq!(back, l);
    }
}
