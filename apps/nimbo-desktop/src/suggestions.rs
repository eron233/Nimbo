//! Local address-bar results, independent of the UI and engine.
pub type Entry<'a> = (&'a str, &'a str);

pub fn find<'a>(query: &str, entries: impl Iterator<Item = Entry<'a>>) -> Vec<Entry<'a>> {
    let typed = query.trim().to_lowercase();
    if typed.len() < 2 { return Vec::new(); }
    let mut found = Vec::new();
    for (title, address) in entries {
        if found.len() == 6 { break; }
        if (address.to_lowercase().contains(&typed) || title.to_lowercase().contains(&typed))
            && !found.iter().any(|(_, a)| *a == address)
        {
            found.push((title, address));
        }
    }
    found
}

/// Keep an address, not an index: asynchronously added visits must not
/// silently retarget a selected row.
#[derive(Default)]
pub struct Selection(Option<String>);
impl Selection {
    pub fn step(&mut self, entries: &[Entry<'_>], forward: bool) {
        if entries.is_empty() { self.clear(); return; }
        let current = entries.iter().position(|(_, address)| Some(*address) == self.0.as_deref());
        let index = match (current, forward) {
            (None, true) => 0,
            (None, false) => entries.len() - 1,
            (Some(i), true) => (i + 1) % entries.len(),
            (Some(i), false) => (i + entries.len() - 1) % entries.len(),
        };
        self.0 = Some(entries[index].1.to_owned());
    }
    pub fn selected<'a>(&self, entries: &[Entry<'a>]) -> Option<&'a str> {
        entries.iter().find_map(|(_, address)| (Some(*address) == self.0.as_deref()).then_some(*address))
    }
    pub fn clear(&mut self) { self.0 = None; }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ENTRIES: [Entry<'static>; 3] = [("Alpha", "one"), ("Beta", "two"), ("Gamma", "three")];

    #[test]
    fn moves_and_wraps_in_both_directions() {
        let mut selection = Selection::default();
        selection.step(&ENTRIES, true);
        assert_eq!(selection.selected(&ENTRIES), Some("one"));
        selection.step(&ENTRIES, true);
        assert_eq!(selection.selected(&ENTRIES), Some("two"));
        selection.step(&ENTRIES, false);
        selection.step(&ENTRIES, false);
        assert_eq!(selection.selected(&ENTRIES), Some("three"));
        selection.step(&ENTRIES, true);
        assert_eq!(selection.selected(&ENTRIES), Some("one"));
    }

    #[test]
    fn reset_and_changed_results_cannot_submit_old_selection() {
        let mut selection = Selection::default();
        selection.step(&ENTRIES, false);
        assert_eq!(selection.selected(&ENTRIES), Some("three"));
        assert_eq!(selection.selected(&ENTRIES[..2]), None);
        selection.clear();
        assert_eq!(selection.selected(&ENTRIES), None);
        selection.step(&[], true);
        assert_eq!(selection.selected(&ENTRIES), None);
    }

    #[test]
    fn preserves_priority_deduplicates_and_bounds_local_matches() {
        let entries = [("First match", "a"), ("Duplicate match", "a"), ("Ignore", "x"),
            ("match", "b"), ("match", "c"), ("match", "d"), ("match", "e"), ("match", "f"), ("match", "g")];
        assert_eq!(find(" MATCH ", entries.into_iter()), [entries[0], entries[3], entries[4], entries[5], entries[6], entries[7]]);
        assert!(find("m", entries.into_iter()).is_empty());
    }
}
