//! Workspace operations on [`Config`].
//!
//! Invariant: every service is in exactly one workspace, and there is always at
//! least one workspace. [`repair`] restores it on load; every function here keeps it.

use uuid::Uuid;

use crate::ServiceId;
use crate::appearance::{AppearanceError, clean_color, clean_image};
use crate::config::{Config, Workspace};

/// Name of the workspace created when none exists.
pub const DEFAULT_WORKSPACE_NAME: &str = "Home";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorkspaceError {
    #[error("no such workspace")]
    WorkspaceNotFound,
    #[error("no such service")]
    ServiceNotFound,
    #[error("a workspace needs a name")]
    EmptyName,
    #[error("the last workspace cannot be removed")]
    LastWorkspace,
    #[error("a workspace name must be {MAX_NAME_CHARS} characters or fewer")]
    NameTooLong,
    #[error("choose a single emoji as the icon")]
    InvalidIcon,
    #[error("at most {MAX_WORKSPACES} workspaces are allowed")]
    TooMany,
    #[error(transparent)]
    Look(#[from] AppearanceError),
}

/// Longest workspace name, in characters.
pub const MAX_NAME_CHARS: usize = 50;
/// Most workspaces a config may hold.
pub const MAX_WORKSPACES: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Next,
    Prev,
}

fn index_of(config: &Config, id: Uuid) -> Result<usize, WorkspaceError> {
    config
        .workspaces
        .iter()
        .position(|w| w.id == id)
        .ok_or(WorkspaceError::WorkspaceNotFound)
}

fn clean_name(name: &str) -> Result<String, WorkspaceError> {
    let name = name.trim();
    if name.is_empty() {
        Err(WorkspaceError::EmptyName)
    } else if name.chars().count() > MAX_NAME_CHARS {
        Err(WorkspaceError::NameTooLong)
    } else {
        Ok(name.to_owned())
    }
}

/// Emoji code points a workspace icon may be built from (pictographs and symbols).
fn is_emoji_base(c: char) -> bool {
    !is_regional_indicator(c)
        && !is_emoji_modifier(c)
        && matches!(u32::from(c),
        0x00A9 | 0x00AE | 0x203C | 0x2049 | 0x2122 | 0x2139
        | 0x2190..=0x21FF
        | 0x231A..=0x23FF
        | 0x24C2
        | 0x25AA..=0x25FE
        | 0x2600..=0x27BF
        | 0x2900..=0x297F
        | 0x2B00..=0x2BFF
        | 0x3030 | 0x303D | 0x3297 | 0x3299
        | 0x1F000..=0x1FAFF)
}

fn is_regional_indicator(c: char) -> bool {
    matches!(u32::from(c), 0x1F1E6..=0x1F1FF)
}

/// Modifiers that attach to the previous emoji: variation selector, keycap,
/// skin tones, and tag characters (subdivision flags).
fn is_emoji_modifier(c: char) -> bool {
    matches!(u32::from(c), 0xFE0F | 0x20E3 | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F)
}

/// Whether `icon` is one emoji: a base, optional modifiers, and further bases
/// only when joined with U+200D, or a regional-indicator pair (a flag), or a
/// keycap (`#`, `*`, a digit, then U+FE0F and U+20E3).
fn is_single_emoji(icon: &str) -> bool {
    let chars: Vec<char> = icon.chars().collect();
    if chars.is_empty() || chars.len() > 16 {
        return false;
    }
    if chars.len() >= 2
        && (chars[0].is_ascii_digit() || matches!(chars[0], '#' | '*'))
        && chars[1..]
            .iter()
            .all(|c| matches!(u32::from(*c), 0xFE0F | 0x20E3))
        && chars.last() == Some(&'\u{20E3}')
    {
        return true;
    }
    if chars.len() == 2 && chars.iter().all(|c| is_regional_indicator(*c)) {
        return true;
    }
    if !is_emoji_base(chars[0]) {
        return false;
    }
    let mut joined = false;
    for c in &chars[1..] {
        if *c == '\u{200D}' {
            joined = true;
        } else if is_emoji_modifier(*c) || (is_emoji_base(*c) && joined) {
            joined = false;
        } else {
            return false;
        }
    }
    !joined
}

/// Trim an icon; empty means none; anything else must be one emoji.
fn clean_icon(icon: Option<&str>) -> Result<Option<String>, WorkspaceError> {
    match icon.map(str::trim) {
        None | Some("") => Ok(None),
        Some(icon) if is_single_emoji(icon) => Ok(Some(icon.to_owned())),
        Some(_) => Err(WorkspaceError::InvalidIcon),
    }
}

/// Move `item` at `from` so it ends at `to` (clamped to the end).
fn move_within<T>(list: &mut Vec<T>, from: usize, to: usize) {
    let item = list.remove(from);
    list.insert(to.min(list.len()), item);
}

pub fn add_workspace(
    config: &mut Config,
    name: &str,
    icon: Option<&str>,
) -> Result<Uuid, WorkspaceError> {
    let name = clean_name(name)?;
    let icon = clean_icon(icon)?;
    if config.workspaces.len() >= MAX_WORKSPACES {
        return Err(WorkspaceError::TooMany);
    }
    let mut ws = Workspace::new(name);
    ws.icon = icon;
    let id = ws.id;
    config.workspaces.push(ws);
    Ok(id)
}

/// Change a workspace's name and icon together (`None` clears the icon).
pub fn update_workspace(
    config: &mut Config,
    id: Uuid,
    name: &str,
    icon: Option<&str>,
) -> Result<(), WorkspaceError> {
    let name = clean_name(name)?;
    let icon = clean_icon(icon)?;
    let i = index_of(config, id)?;
    config.workspaces[i].name = name;
    config.workspaces[i].icon = icon;
    Ok(())
}

/// Check a workspace's picture and colour without touching a config, so a caller
/// can reject bad input before it changes anything.
pub fn clean_look(
    image: Option<String>,
    color: Option<String>,
) -> Result<(Option<String>, Option<String>), WorkspaceError> {
    Ok((clean_image(image)?, clean_color(color)?))
}

/// Set a workspace's picture (a rasterised logo or upload) and chip colour.
pub fn set_workspace_look(
    config: &mut Config,
    id: Uuid,
    image: Option<String>,
    color: Option<String>,
) -> Result<(), WorkspaceError> {
    let (image, color) = clean_look(image, color)?;
    let i = index_of(config, id)?;
    config.workspaces[i].image = image;
    config.workspaces[i].color = color;
    Ok(())
}

/// Remove a workspace. Its services move to the previous workspace (or the next,
/// when it was first) and are appended after that workspace's own. Returns the
/// workspace that received them.
pub fn remove_workspace(config: &mut Config, id: Uuid) -> Result<Uuid, WorkspaceError> {
    let i = index_of(config, id)?;
    if config.workspaces.len() == 1 {
        return Err(WorkspaceError::LastWorkspace);
    }
    let removed = config.workspaces.remove(i);
    let target = if i > 0 { i - 1 } else { 0 };
    let dest = &mut config.workspaces[target];
    dest.service_ids.extend(removed.service_ids);
    Ok(dest.id)
}

pub fn reorder_workspace(
    config: &mut Config,
    id: Uuid,
    new_index: usize,
) -> Result<(), WorkspaceError> {
    let from = index_of(config, id)?;
    move_within(&mut config.workspaces, from, new_index);
    Ok(())
}

/// Reorder a service inside its workspace.
pub fn reorder_service(
    config: &mut Config,
    workspace: Uuid,
    service: ServiceId,
    new_index: usize,
) -> Result<(), WorkspaceError> {
    let w = index_of(config, workspace)?;
    let ids = &mut config.workspaces[w].service_ids;
    let from = ids
        .iter()
        .position(|s| *s == service)
        .ok_or(WorkspaceError::ServiceNotFound)?;
    move_within(ids, from, new_index);
    Ok(())
}

/// Move a service to another workspace, at `index` (end when `None` or too large).
pub fn move_service(
    config: &mut Config,
    service: ServiceId,
    to: Uuid,
    index: Option<usize>,
) -> Result<(), WorkspaceError> {
    if !config.services.iter().any(|s| s.id == service) {
        return Err(WorkspaceError::ServiceNotFound);
    }
    let dest = index_of(config, to)?;
    for ws in &mut config.workspaces {
        if ws.service_ids.contains(&service) {
            ws.service_ids.retain(|s| *s != service);
            if ws.last_active_service_id == Some(service) {
                ws.last_active_service_id = None;
            }
        }
    }
    let ids = &mut config.workspaces[dest].service_ids;
    let at = index.map_or(ids.len(), |i| i.min(ids.len()));
    ids.insert(at, service);
    Ok(())
}

/// Add a new service to a workspace (used by Add Service).
pub fn assign_service(
    config: &mut Config,
    service: ServiceId,
    workspace: Uuid,
) -> Result<(), WorkspaceError> {
    move_service(config, service, workspace, None)
}

/// Drop a removed service from every workspace.
pub fn forget_service(config: &mut Config, service: ServiceId) {
    for ws in &mut config.workspaces {
        ws.service_ids.retain(|s| *s != service);
        if ws.last_active_service_id == Some(service) {
            ws.last_active_service_id = None;
        }
    }
}

/// Delete a service from the config: the service itself and every workspace
/// reference. Returns false when it did not exist.
pub fn delete_service(config: &mut Config, service: ServiceId) -> bool {
    let before = config.services.len();
    config.services.retain(|s| s.id != service);
    forget_service(config, service);
    config.services.len() != before
}

/// The workspace holding `service`.
pub fn workspace_of(config: &Config, service: ServiceId) -> Option<Uuid> {
    config
        .workspaces
        .iter()
        .find(|w| w.service_ids.contains(&service))
        .map(|w| w.id)
}

/// Enabled services of a workspace, in rail order.
pub fn enabled_services(config: &Config, workspace: Uuid) -> Vec<ServiceId> {
    let Some(ws) = config.workspaces.iter().find(|w| w.id == workspace) else {
        return Vec::new();
    };
    ws.service_ids
        .iter()
        .copied()
        .filter(|id| config.services.iter().any(|s| s.id == *id && s.enabled))
        .collect()
}

/// `Ctrl+N`: the Nth (1-based) enabled service of the workspace.
pub fn nth_service(config: &Config, workspace: Uuid, n: u8) -> Option<ServiceId> {
    let i = usize::from(n).checked_sub(1)?;
    enabled_services(config, workspace).get(i).copied()
}

/// `Ctrl+Alt+N`: the Nth (1-based) workspace.
pub fn nth_workspace(config: &Config, n: u8) -> Option<Uuid> {
    let i = usize::from(n).checked_sub(1)?;
    config.workspaces.get(i).map(|w| w.id)
}

/// `Ctrl+Tab` and `Ctrl+Shift+Tab`: wrap around the enabled services. With no
/// (or an unknown) current service, `Next` gives the first and `Prev` the last.
pub fn step_service(
    config: &Config,
    workspace: Uuid,
    current: Option<ServiceId>,
    step: Step,
) -> Option<ServiceId> {
    let list = enabled_services(config, workspace);
    if list.is_empty() {
        return None;
    }
    let pos = current.and_then(|c| list.iter().position(|s| *s == c));
    let i = match (pos, step) {
        (Some(p), Step::Next) => (p + 1) % list.len(),
        (Some(p), Step::Prev) => (p + list.len() - 1) % list.len(),
        (None, Step::Next) => 0,
        (None, Step::Prev) => list.len() - 1,
    };
    list.get(i).copied()
}

/// The service to show when a workspace is shown: its last active one when that
/// is still in it and enabled, else the first enabled one.
pub fn initial_service(config: &Config, workspace: Uuid) -> Option<ServiceId> {
    let list = enabled_services(config, workspace);
    let last = config
        .workspaces
        .iter()
        .find(|w| w.id == workspace)
        .and_then(|w| w.last_active_service_id);
    last.filter(|id| list.contains(id))
        .or(list.first().copied())
}

/// Restore the invariants. Returns true when something changed (so the caller saves).
///
/// - at least one workspace exists;
/// - ids that match no service are dropped, and a service listed twice keeps its first place;
/// - services in no workspace go to the first workspace, in config order;
/// - `last_active_service_id` that is no longer in its workspace is cleared.
pub fn repair(config: &mut Config) -> bool {
    let before = (config.workspaces.clone(), config.services.len());
    if config.workspaces.is_empty() {
        config
            .workspaces
            .push(Workspace::new(DEFAULT_WORKSPACE_NAME));
    }
    let mut seen = std::collections::HashSet::new();
    for ws in &mut config.workspaces {
        ws.service_ids
            .retain(|id| config.services.iter().any(|s| s.id == *id) && seen.insert(*id));
        if let Some(last) = ws.last_active_service_id
            && !ws.service_ids.contains(&last)
        {
            ws.last_active_service_id = None;
        }
    }
    for svc in &config.services {
        if seen.insert(svc.id) {
            config.workspaces[0].service_ids.push(svc.id);
        }
    }
    before.0 != config.workspaces
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::config::ServiceConfig;

    /// Two workspaces: "A" holds a, b, c (b disabled) and "B" holds d.
    struct Fixture {
        config: Config,
        a_ws: Uuid,
        b_ws: Uuid,
        ids: [ServiceId; 4],
    }

    fn fixture() -> Fixture {
        let mut config = Config::default();
        let mut ids = [Uuid::nil(); 4];
        for (i, name) in ["a", "b", "c", "d"].iter().enumerate() {
            let svc = ServiceConfig::new("custom", *name, "https://example.com");
            ids[i] = svc.id;
            config.services.push(svc);
        }
        config.services[1].enabled = false;
        let a_ws = add_workspace(&mut config, "A", None).unwrap();
        let b_ws = add_workspace(&mut config, "B", None).unwrap();
        for id in &ids[..3] {
            assign_service(&mut config, *id, a_ws).unwrap();
        }
        assign_service(&mut config, ids[3], b_ws).unwrap();
        Fixture {
            config,
            a_ws,
            b_ws,
            ids,
        }
    }

    fn ids_of(config: &Config, ws: Uuid) -> Vec<ServiceId> {
        config
            .workspaces
            .iter()
            .find(|w| w.id == ws)
            .unwrap()
            .service_ids
            .clone()
    }

    /// Every service in exactly one workspace, no unknown ids, at least one workspace.
    fn assert_invariant(config: &Config) {
        assert!(!config.workspaces.is_empty());
        for svc in &config.services {
            let n = config
                .workspaces
                .iter()
                .filter(|w| w.service_ids.contains(&svc.id))
                .count();
            assert_eq!(n, 1, "service {} is in {n} workspaces", svc.name);
        }
        for ws in &config.workspaces {
            for id in &ws.service_ids {
                assert!(config.services.iter().any(|s| s.id == *id));
            }
        }
    }

    #[test]
    fn add_and_rename_trim_and_reject_empty() {
        let mut config = Config::default();
        let id = add_workspace(&mut config, "  Work  ", None).unwrap();
        assert_eq!(config.workspaces[0].name, "Work");
        assert_eq!(
            add_workspace(&mut config, "  ", None),
            Err(WorkspaceError::EmptyName)
        );
        update_workspace(&mut config, id, " Play ", None).unwrap();
        assert_eq!(config.workspaces[0].name, "Play");
        assert_eq!(
            update_workspace(&mut config, id, "", None),
            Err(WorkspaceError::EmptyName)
        );
        assert_eq!(
            update_workspace(&mut config, Uuid::now_v7(), "x", None),
            Err(WorkspaceError::WorkspaceNotFound)
        );
        let long = "x".repeat(MAX_NAME_CHARS + 1);
        assert_eq!(
            add_workspace(&mut config, &long, None),
            Err(WorkspaceError::NameTooLong)
        );
        assert!(add_workspace(&mut config, &"x".repeat(MAX_NAME_CHARS), None).is_ok());
    }

    #[test]
    fn icons_must_be_one_emoji() {
        let mut config = Config::default();
        for good in ["🏢", "🏠", "❤️", "👍🏽", "👩‍💻", "🇦🇺", "1️⃣", "🏴󠁧󠁢󠁥󠁮󠁧󠁿"]
        {
            assert!(
                add_workspace(&mut config, "w", Some(good)).is_ok(),
                "{good}"
            );
        }
        for bad in ["a", "ab", "🏢🏠", "🏢a", "1", "\u{200D}", "👩\u{200D}", "🇦"] {
            assert_eq!(
                add_workspace(&mut config, "w", Some(bad)),
                Err(WorkspaceError::InvalidIcon),
                "{bad:?}"
            );
        }
        let id = add_workspace(&mut config, "n", Some("  ")).unwrap();
        let ws = config.workspaces.iter().find(|w| w.id == id).unwrap();
        assert_eq!(ws.icon, None, "blank means no icon");
        update_workspace(&mut config, id, "n", Some("🏠")).unwrap();
        update_workspace(&mut config, id, "n", None).unwrap();
        let ws = config.workspaces.iter().find(|w| w.id == id).unwrap();
        assert_eq!(ws.icon, None, "update with None clears the icon");
    }

    #[test]
    fn looks_are_validated_and_normalised() {
        let mut config = Config::default();
        let id = add_workspace(&mut config, "w", None).unwrap();
        let png = "data:image/png;base64,iVBORw0KGgo=".to_owned();
        set_workspace_look(&mut config, id, Some(png.clone()), Some("#ABC".into())).unwrap();
        assert_eq!(config.workspaces[0].image.as_deref(), Some(png.as_str()));
        assert_eq!(config.workspaces[0].color.as_deref(), Some("#aabbcc"));
        assert!(matches!(
            set_workspace_look(&mut config, id, None, Some("red".into())),
            Err(WorkspaceError::Look(AppearanceError::BadColor))
        ));
        assert!(matches!(
            set_workspace_look(&mut config, id, Some("https://x/a.png".into()), None),
            Err(WorkspaceError::Look(AppearanceError::BadImage))
        ));
        // A rejected change leaves the old look alone.
        assert_eq!(config.workspaces[0].color.as_deref(), Some("#aabbcc"));
        set_workspace_look(&mut config, id, None, None).unwrap();
        assert_eq!(config.workspaces[0].image, None);
        assert!(matches!(
            set_workspace_look(&mut config, Uuid::now_v7(), None, None),
            Err(WorkspaceError::WorkspaceNotFound)
        ));
    }

    #[test]
    fn workspaces_are_capped() {
        let mut config = Config::default();
        for i in 0..MAX_WORKSPACES {
            add_workspace(&mut config, &format!("w{i}"), None).unwrap();
        }
        assert_eq!(
            add_workspace(&mut config, "one more", None),
            Err(WorkspaceError::TooMany)
        );
    }

    #[test]
    fn remove_moves_services_to_the_previous_workspace() {
        let mut f = fixture();
        let target = remove_workspace(&mut f.config, f.b_ws).unwrap();
        assert_eq!(target, f.a_ws);
        assert_eq!(ids_of(&f.config, f.a_ws), f.ids.to_vec());
        assert_invariant(&f.config);
    }

    #[test]
    fn removing_the_first_workspace_moves_services_to_the_next() {
        let mut f = fixture();
        let target = remove_workspace(&mut f.config, f.a_ws).unwrap();
        assert_eq!(target, f.b_ws);
        assert_eq!(
            ids_of(&f.config, f.b_ws),
            vec![f.ids[3], f.ids[0], f.ids[1], f.ids[2]]
        );
        assert_invariant(&f.config);
    }

    #[test]
    fn the_last_workspace_cannot_be_removed() {
        let mut config = Config::default();
        let id = add_workspace(&mut config, "Only", None).unwrap();
        assert_eq!(
            remove_workspace(&mut config, id),
            Err(WorkspaceError::LastWorkspace)
        );
        assert_eq!(config.workspaces.len(), 1);
        assert_eq!(
            remove_workspace(&mut config, Uuid::now_v7()),
            Err(WorkspaceError::WorkspaceNotFound)
        );
    }

    #[test]
    fn reorder_workspaces_and_services() {
        let mut f = fixture();
        reorder_workspace(&mut f.config, f.b_ws, 0).unwrap();
        assert_eq!(f.config.workspaces[0].id, f.b_ws);
        reorder_workspace(&mut f.config, f.b_ws, 99).unwrap();
        assert_eq!(f.config.workspaces[1].id, f.b_ws);

        reorder_service(&mut f.config, f.a_ws, f.ids[2], 0).unwrap();
        assert_eq!(
            ids_of(&f.config, f.a_ws),
            vec![f.ids[2], f.ids[0], f.ids[1]]
        );
        reorder_service(&mut f.config, f.a_ws, f.ids[2], 99).unwrap();
        assert_eq!(
            ids_of(&f.config, f.a_ws),
            vec![f.ids[0], f.ids[1], f.ids[2]]
        );
        assert_eq!(
            reorder_service(&mut f.config, f.a_ws, f.ids[3], 0),
            Err(WorkspaceError::ServiceNotFound)
        );
        assert_invariant(&f.config);
    }

    #[test]
    fn move_service_between_workspaces() {
        let mut f = fixture();
        f.config.workspaces[0].last_active_service_id = Some(f.ids[2]);
        move_service(&mut f.config, f.ids[2], f.b_ws, Some(0)).unwrap();
        assert_eq!(ids_of(&f.config, f.b_ws), vec![f.ids[2], f.ids[3]]);
        assert_eq!(ids_of(&f.config, f.a_ws), vec![f.ids[0], f.ids[1]]);
        // Its old workspace no longer points at it.
        assert_eq!(f.config.workspaces[0].last_active_service_id, None);
        // Moving to the workspace it is already in just repositions it.
        move_service(&mut f.config, f.ids[2], f.b_ws, None).unwrap();
        assert_eq!(ids_of(&f.config, f.b_ws), vec![f.ids[3], f.ids[2]]);
        assert_invariant(&f.config);

        assert_eq!(
            move_service(&mut f.config, Uuid::now_v7(), f.b_ws, None),
            Err(WorkspaceError::ServiceNotFound)
        );
        assert_eq!(
            move_service(&mut f.config, f.ids[0], Uuid::now_v7(), None),
            Err(WorkspaceError::WorkspaceNotFound)
        );
        // A failed move changes nothing.
        assert_eq!(ids_of(&f.config, f.a_ws), vec![f.ids[0], f.ids[1]]);
    }

    #[test]
    fn forget_service_clears_every_reference() {
        let mut f = fixture();
        f.config.workspaces[0].last_active_service_id = Some(f.ids[0]);
        forget_service(&mut f.config, f.ids[0]);
        assert_eq!(ids_of(&f.config, f.a_ws), vec![f.ids[1], f.ids[2]]);
        assert_eq!(f.config.workspaces[0].last_active_service_id, None);
        assert_eq!(workspace_of(&f.config, f.ids[0]), None);
        assert_eq!(workspace_of(&f.config, f.ids[3]), Some(f.b_ws));
    }

    #[test]
    fn delete_service_removes_it_everywhere() {
        let mut f = fixture();
        assert!(delete_service(&mut f.config, f.ids[0]));
        assert_eq!(f.config.services.len(), 3);
        assert_eq!(workspace_of(&f.config, f.ids[0]), None);
        assert!(!delete_service(&mut f.config, f.ids[0]));
        assert_invariant(&f.config);
    }

    #[test]
    fn nth_skips_disabled_services_and_bad_numbers() {
        let f = fixture();
        assert_eq!(nth_service(&f.config, f.a_ws, 1), Some(f.ids[0]));
        // b is disabled, so the second slot is c.
        assert_eq!(nth_service(&f.config, f.a_ws, 2), Some(f.ids[2]));
        assert_eq!(nth_service(&f.config, f.a_ws, 3), None);
        assert_eq!(nth_service(&f.config, f.a_ws, 0), None);
        assert_eq!(nth_service(&f.config, Uuid::now_v7(), 1), None);
        assert_eq!(nth_workspace(&f.config, 1), Some(f.a_ws));
        assert_eq!(nth_workspace(&f.config, 2), Some(f.b_ws));
        assert_eq!(nth_workspace(&f.config, 3), None);
        assert_eq!(nth_workspace(&f.config, 0), None);
    }

    #[test]
    fn step_wraps_and_handles_missing_current() {
        let f = fixture();
        let (a, c) = (f.ids[0], f.ids[2]);
        let step = |cur, s| step_service(&f.config, f.a_ws, cur, s);
        assert_eq!(step(Some(a), Step::Next), Some(c));
        assert_eq!(step(Some(c), Step::Next), Some(a));
        assert_eq!(step(Some(a), Step::Prev), Some(c));
        assert_eq!(step(Some(c), Step::Prev), Some(a));
        assert_eq!(step(None, Step::Next), Some(a));
        assert_eq!(step(None, Step::Prev), Some(c));
        // A service from another workspace counts as no current service.
        assert_eq!(step(Some(f.ids[3]), Step::Next), Some(a));
        // The disabled service is skipped even when it is the current one.
        assert_eq!(step(Some(f.ids[1]), Step::Next), Some(a));
        assert_eq!(
            step_service(&f.config, Uuid::now_v7(), None, Step::Next),
            None
        );
    }

    #[test]
    fn step_with_one_service_stays_on_it() {
        let f = fixture();
        let d = f.ids[3];
        assert_eq!(
            step_service(&f.config, f.b_ws, Some(d), Step::Next),
            Some(d)
        );
        assert_eq!(
            step_service(&f.config, f.b_ws, Some(d), Step::Prev),
            Some(d)
        );
    }

    #[test]
    fn initial_service_prefers_last_active_then_first_enabled() {
        let mut f = fixture();
        assert_eq!(initial_service(&f.config, f.a_ws), Some(f.ids[0]));
        f.config.workspaces[0].last_active_service_id = Some(f.ids[2]);
        assert_eq!(initial_service(&f.config, f.a_ws), Some(f.ids[2]));
        // Disabled, or no longer in the workspace: fall back.
        f.config.workspaces[0].last_active_service_id = Some(f.ids[1]);
        assert_eq!(initial_service(&f.config, f.a_ws), Some(f.ids[0]));
        f.config.workspaces[0].last_active_service_id = Some(f.ids[3]);
        assert_eq!(initial_service(&f.config, f.a_ws), Some(f.ids[0]));
        // Nothing enabled at all.
        for s in &mut f.config.services {
            s.enabled = false;
        }
        assert_eq!(initial_service(&f.config, f.a_ws), None);
    }

    #[test]
    fn repair_creates_a_workspace_and_adopts_orphans() {
        let mut config = Config::default();
        let a = ServiceConfig::new("custom", "a", "https://a.example");
        let b = ServiceConfig::new("custom", "b", "https://b.example");
        config.services.extend([a.clone(), b.clone()]);
        assert!(repair(&mut config));
        assert_eq!(config.workspaces.len(), 1);
        assert_eq!(config.workspaces[0].name, DEFAULT_WORKSPACE_NAME);
        assert_eq!(config.workspaces[0].service_ids, vec![a.id, b.id]);
        assert_invariant(&config);
    }

    #[test]
    fn repair_fixes_duplicates_unknown_ids_and_stale_last_active() {
        let mut f = fixture();
        let ghost = Uuid::now_v7();
        // d is also listed in A; ghost is in B; B's last active points at a (not in B).
        f.config.workspaces[0].service_ids.push(f.ids[3]);
        f.config.workspaces[1].service_ids.push(ghost);
        f.config.workspaces[1].last_active_service_id = Some(f.ids[0]);
        assert!(repair(&mut f.config));
        // d keeps its first listing (workspace A), and B is left empty.
        assert_eq!(
            ids_of(&f.config, f.a_ws),
            vec![f.ids[0], f.ids[1], f.ids[2], f.ids[3]]
        );
        assert!(ids_of(&f.config, f.b_ws).is_empty());
        assert_eq!(f.config.workspaces[1].last_active_service_id, None);
        assert_invariant(&f.config);
    }

    #[test]
    fn repair_is_a_no_op_on_a_good_config() {
        let mut f = fixture();
        let before = f.config.clone();
        assert!(!repair(&mut f.config));
        assert_eq!(f.config, before);
        assert!(repair(&mut Config::default()), "an empty config gains Home");
    }
}
