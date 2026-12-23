//! Versioned snapshots of committed, local desktop state.
use super::{DesktopModel, LocalDestination};
use crate::{
    validate_group_name, CoreError, Page, Session, MAX_GROUP_BYTES, MAX_HISTORY, MAX_TABS,
};
use std::collections::HashSet;

const LEGACY_MAGIC: &[u8] = b"NMS\x01";
const MAGIC: &[u8] = b"NMS\x02";
pub const MAX_SNAPSHOT_BYTES: usize = 9 + MAX_TABS * (4 + MAX_GROUP_BYTES + MAX_HISTORY);

#[derive(Debug)]
pub enum SnapshotError {
    InvalidSnapshot,
    UnsupportedPage,
    Core(CoreError),
}

impl std::fmt::Display for SnapshotError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidSnapshot => formatter.write_str("Invalid Nimbo session snapshot"),
            Self::UnsupportedPage => formatter.write_str("Session contains an unsupported page"),
            Self::Core(error) => write!(formatter, "Could not restore session: {error}"),
        }
    }
}

impl std::error::Error for SnapshotError {}

impl From<CoreError> for SnapshotError {
    fn from(error: CoreError) -> Self {
        Self::Core(error)
    }
}

impl DesktopModel {
    pub fn snapshot(&self) -> Result<Vec<u8>, SnapshotError> {
        let selected = self
            .selected_index()
            .ok_or(SnapshotError::InvalidSnapshot)?;
        let mut output = MAGIC.to_vec();
        output.extend_from_slice(&(self.session.tabs().len() as u16).to_le_bytes());
        output.extend_from_slice(&(selected as u16).to_le_bytes());
        output.push(
            self.favorites()
                .fold(0, |mask, page| mask | (1 << page.slot())),
        );
        for tab in self.session.tabs() {
            output.extend_from_slice(&[
                tab.history_len() as u8,
                tab.cursor as u8,
                u8::from(tab.pinned()),
            ]);
            let group = tab.group().unwrap_or_default();
            output.push(group.len() as u8);
            output.extend_from_slice(group.as_bytes());
            for (page, _) in tab.history_entries() {
                let destination = LocalDestination::from_address(super::address(page))
                    .ok_or(SnapshotError::UnsupportedPage)?;
                output.push(destination.slot() as u8);
            }
        }
        Ok(output)
    }

    pub fn from_snapshot(bytes: &[u8]) -> Result<Self, SnapshotError> {
        if bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err(SnapshotError::InvalidSnapshot);
        }
        let (mut bytes, has_groups) = if let Some(bytes) = bytes.strip_prefix(MAGIC) {
            (bytes, true)
        } else if let Some(bytes) = bytes.strip_prefix(LEGACY_MAGIC) {
            (bytes, false)
        } else {
            return Err(SnapshotError::InvalidSnapshot);
        };
        let [tab_a, tab_b, selected_a, selected_b, favorite_bits] = take(&mut bytes)?;
        let count = usize::from(u16::from_le_bytes([tab_a, tab_b]));
        let selected = usize::from(u16::from_le_bytes([selected_a, selected_b]));
        if !(1..=MAX_TABS).contains(&count) || selected >= count || favorite_bits & !0b111 != 0 {
            return Err(SnapshotError::InvalidSnapshot);
        }
        let mut session = Session::new();
        let mut groups = HashSet::new();
        let mut previous_group = None;
        for _ in 0..count {
            let [length, cursor, pinned] = take(&mut bytes)?;
            let length = usize::from(length);
            let group = if has_groups {
                read_group(&mut bytes)?
            } else {
                None
            };
            if group != previous_group {
                if let Some(name) = group {
                    if !groups.insert(name) {
                        return Err(SnapshotError::InvalidSnapshot);
                    }
                }
                previous_group = group;
            }
            if !(1..=MAX_HISTORY).contains(&length)
                || usize::from(cursor) >= length
                || pinned > 1
                || bytes.len() < length
            {
                return Err(SnapshotError::InvalidSnapshot);
            }
            let (entries, remaining) = bytes.split_at(length);
            bytes = remaining;
            let history = entries
                .iter()
                .map(|&entry| {
                    LocalDestination::ALL
                        .get(usize::from(entry))
                        .map(|page| page.page())
                        .ok_or(SnapshotError::InvalidSnapshot)
                })
                .collect::<Result<Vec<Page>, _>>()?;
            let id = session.open(history[0].clone())?;
            let tab = session.tab_mut(id)?;
            tab.history = history;
            tab.cursor = usize::from(cursor);
            tab.pinned = pinned == 1;
            tab.group = group.map(str::to_owned);
        }
        if !bytes.is_empty() {
            return Err(SnapshotError::InvalidSnapshot);
        }
        session.activate(session.tabs()[selected].id())?;
        let favorites = std::array::from_fn(|slot| favorite_bits & (1 << slot) != 0);
        Ok(Self { session, favorites })
    }
}

fn read_group<'a>(bytes: &mut &'a [u8]) -> Result<Option<&'a str>, SnapshotError> {
    let [length] = take(bytes)?;
    if length == 0 {
        return Ok(None);
    }
    let (name, rest) = bytes
        .split_at_checked(usize::from(length))
        .ok_or(SnapshotError::InvalidSnapshot)?;
    let name = std::str::from_utf8(name).map_err(|_| SnapshotError::InvalidSnapshot)?;
    if validate_group_name(name).ok() != Some(name) {
        return Err(SnapshotError::InvalidSnapshot);
    }
    *bytes = rest;
    Ok(Some(name))
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N], SnapshotError> {
    let (head, rest) = bytes
        .split_first_chunk::<N>()
        .ok_or(SnapshotError::InvalidSnapshot)?;
    *bytes = rest;
    Ok(*head)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::Command;

    #[test]
    fn restores_committed_tab_history_selection_pins_and_favorites() {
        let mut model = DesktopModel::new().unwrap();
        for command in [
            Command::Documents,
            Command::MarkCurrent,
            Command::About,
            Command::Back,
            Command::NewTab,
            Command::About,
            Command::Select(0),
        ] {
            model.execute(command).unwrap();
        }
        let id = model.session().active().unwrap();
        model.session.set_pinned(id, true).unwrap();
        model.session.start_navigation(id, Page::NewTab).unwrap();
        let bytes = model.snapshot().unwrap();
        let mut restored = DesktopModel::from_snapshot(&bytes).unwrap();
        assert_eq!(restored.snapshot().unwrap(), bytes);
        assert_eq!(restored.selected_index(), Some(0));
        assert_eq!(
            restored.favorites().next().unwrap().address(),
            "nimbo://documents"
        );
        let active = restored
            .session()
            .tab(restored.session().active().unwrap())
            .unwrap();
        assert!(active.pinned());
        assert!(active.pending_navigation().is_none());
        restored.execute(Command::Forward).unwrap();
        assert_eq!(
            restored.active_page().map(super::super::address),
            Some("nimbo://about")
        );
        restored.execute(Command::NewTab).unwrap();
        assert_eq!(restored.session().tabs().len(), 3);
    }

    #[test]
    fn rejects_truncated_unknown_and_out_of_bounds_snapshots() {
        let bytes = DesktopModel::new().unwrap().snapshot().unwrap();
        for length in 0..bytes.len() {
            assert!(DesktopModel::from_snapshot(&bytes[..length]).is_err());
        }
        for (index, value) in [
            (3, 3),
            (4, 0),
            (6, 2),
            (8, 8),
            (9, 129),
            (10, 1),
            (11, 2),
            (12, 254),
        ] {
            let mut invalid = bytes.clone();
            invalid[index] = value;
            assert!(DesktopModel::from_snapshot(&invalid).is_err());
        }
        let mut trailing = bytes;
        trailing.push(0);
        assert!(DesktopModel::from_snapshot(&trailing).is_err());
        assert!(DesktopModel::from_snapshot(&vec![0; MAX_SNAPSHOT_BYTES + 1]).is_err());
    }
    #[test]
    fn restores_version_one_and_rejects_noncontiguous_groups() {
        let old = b"NMS\x01\x01\x00\x00\x00\x02\x02\x01\x00\x00\x01";
        let restored = DesktopModel::from_snapshot(old).unwrap();
        assert_eq!(
            restored.active_page().map(super::super::address),
            Some("nimbo://documents")
        );
        assert_eq!(restored.active_group(), None);
        assert!(restored.can_go_back());
        assert_eq!(&restored.snapshot().unwrap()[..4], b"NMS\x02");

        let mut discontiguous = b"NMS\x02\x03\x00\x00\x00\x00".to_vec();
        for name in [b"Work".as_slice(), b"Other", b"Work"] {
            discontiguous.extend_from_slice(&[1, 0, 0, name.len() as u8]);
            discontiguous.extend_from_slice(name);
            discontiguous.push(0);
        }
        assert!(DesktopModel::from_snapshot(&discontiguous).is_err());
    }

    #[test]
    fn persists_named_groups_after_reorder() {
        let mut model = DesktopModel::new().unwrap();
        model.set_active_group(Some(" Pesquisa ")).unwrap();
        model.execute(Command::NewTab).unwrap();
        model.execute(Command::NewTab).unwrap();
        model.set_active_group(Some("Pesquisa")).unwrap();
        assert_eq!(model.selected_index(), Some(1));
        let bytes = model.snapshot().unwrap();
        let restored = DesktopModel::from_snapshot(&bytes).unwrap();
        assert_eq!(restored.selected_index(), Some(1));
        assert_eq!(restored.active_group(), Some("Pesquisa"));
        assert_eq!(
            restored
                .session()
                .tabs()
                .iter()
                .map(crate::Tab::group)
                .collect::<Vec<_>>(),
            [Some("Pesquisa"), Some("Pesquisa"), None]
        );
    }
}
