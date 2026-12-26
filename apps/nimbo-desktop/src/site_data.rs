//! Trustworthy reporting for the subset of site data that Servo 0.9 exposes.
//! No paths or OS files are touched by this module.

/// The four independent categories exposed by the pinned engine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SiteDataSelection {
    pub cookies: bool,
    pub local_storage: bool,
    pub session_storage: bool,
    pub http_cache: bool,
}

impl SiteDataSelection {
    pub const fn all() -> Self {
        Self { cookies: true, local_storage: true, session_storage: true, http_cache: true }
    }

    pub const fn any(self) -> bool {
        self.cookies || self.local_storage || self.session_storage || self.http_cache
    }
}

pub const NOT_CLEARED: &str = "IndexedDB, CacheStorage, service workers, histórico, favoritos e senhas salvas não são abrangidos.";

pub const RECREATION_WARNING: &str = "Páginas abertas e service workers podem recriar dados; o inventário do motor não é uma garantia de apagamento forense.";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SiteDataSnapshot {
    /// Counts of sites or cache entries returned by the native query after
    /// clearing. None means the category was not selected or checked.
    pub cookies_remaining: Option<usize>,
    pub local_storage_remaining: Option<usize>,
    pub session_storage_remaining: Option<usize>,
    pub http_cache_remaining: Option<usize>,
}

impl SiteDataSnapshot {
    pub fn notice(&self) -> String {
        let mut checked = Vec::new();
        for (name, count) in [
            ("Cookies (sites)", self.cookies_remaining),
            ("localStorage (sites)", self.local_storage_remaining),
            ("sessionStorage (sites)", self.session_storage_remaining),
            ("cache HTTP (entradas)", self.http_cache_remaining),
        ] {
            if let Some(count) = count {
                checked.push(format!("{name}: {count}"));
            }
        }
        if checked.is_empty() {
            return "Nenhuma categoria escolhida; nada foi apagado.".into();
        }
        // The native API does not return a success/error for every deletion.
        // Report what its subsequent inventory said, not permanent erasure.
        format!(
            "Limpeza solicitada. Contagem retornada pelo motor nas categorias escolhidas: {}. {} {}",
            checked.join("; "), NOT_CLEARED, RECREATION_WARNING
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_can_be_empty_or_independent() {
        assert!(!SiteDataSelection::default().any());
        let cookies = SiteDataSelection { cookies: true, ..Default::default() };
        assert!(cookies.any());
        assert!(!cookies.local_storage && !cookies.session_storage && !cookies.http_cache);
        let all = SiteDataSelection::all();
        assert!(all.cookies && all.local_storage && all.session_storage && all.http_cache);
    }

    #[test]
    fn notice_only_reports_checked_categories_and_explicit_limitations() {
        let snapshot = SiteDataSnapshot { cookies_remaining: Some(0), ..Default::default() };
        let text = snapshot.notice();
        assert!(text.contains("Cookies (sites): 0"));
        assert!(!text.contains("localStorage (sites):"));
        assert!(!text.contains("cache HTTP (entradas):"));
        for category in ["IndexedDB", "CacheStorage", "service workers", "senhas salvas"] {
            assert!(text.contains(category));
        }
        assert!(text.contains("não é uma garantia de apagamento forense"));
        assert!(!text.contains("todos os dados"));
    }

    #[test]
    fn nonzero_and_unselected_are_not_success() {
        let snapshot = SiteDataSnapshot { http_cache_remaining: Some(3), ..Default::default() };
        let text = snapshot.notice();
        assert!(text.contains("cache HTTP (entradas): 3"));
        assert!(!text.contains("limpos"));
        assert!(SiteDataSnapshot::default().notice().contains("nada foi apagado"));
    }
}
