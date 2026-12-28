use spil_protocol::{Capabilities, CatalogKind, CatalogPage, CatalogQuery};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CatalogError {
    #[error("catalog search must be at most 256 bytes")]
    Query,
    #[error("catalog page size must be 1 through 100")]
    Limit,
    #[error("invalid catalog cursor")]
    Cursor,
}

/// Match IDs and titles case-insensitively in declaration order. Only the returned
/// page is cloned. Reuse a cursor only with the same catalog, kind and query.
pub fn catalog_search(
    caps: &Capabilities,
    query: &CatalogQuery,
) -> Result<CatalogPage, CatalogError> {
    if query.query.len() > 256 {
        return Err(CatalogError::Query);
    }
    if !(1..=100).contains(&query.limit) {
        return Err(CatalogError::Limit);
    }
    let offset = match query.cursor.as_deref() {
        None => 0,
        Some(s) if s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit()) => {
            s.parse::<usize>().map_err(|_| CatalogError::Cursor)?
        }
        Some(_) => return Err(CatalogError::Cursor),
    };
    let needle = query.query.trim().to_lowercase();
    let matches = |s: &str| needle.is_empty() || s.to_lowercase().contains(&needle);
    let limit = query.limit as usize;
    let mut result = CatalogPage::default();
    let more = match query.kind {
        CatalogKind::Actions => {
            let mut rows = caps
                .actions
                .iter()
                .filter(|a| matches(&a.id) || matches(&a.title))
                .skip(offset);
            result.actions.extend(rows.by_ref().take(limit).cloned());
            rows.next().is_some()
        }
        CatalogKind::State => {
            let mut rows = caps
                .state
                .iter()
                .filter(|s| matches(&s.key) || s.title.as_deref().is_some_and(matches))
                .skip(offset);
            result.state.extend(rows.by_ref().take(limit).cloned());
            rows.next().is_some()
        }
    };
    if query.cursor.is_some()
        && (offset == 0 || result.actions.is_empty() && result.state.is_empty())
    {
        return Err(CatalogError::Cursor);
    }
    if more {
        result.next_cursor = Some((offset + limit).to_string());
    }
    Ok(result)
}
