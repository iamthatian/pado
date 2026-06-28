//! Frecency scoring and deterministic sorting for tracked projects.

use super::TrackedProject;
use chrono::{DateTime, Utc};
use std::str::FromStr;

/// Sort order for listing tracked projects.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SortOrder {
    #[default]
    Frecency,
    Access,
    Name,
    Time,
}

impl SortOrder {
    /// Parses a sort-order label, defaulting to [`SortOrder::Frecency`] for unrecognized values.
    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "access" | "frequency" => Self::Access,
            "name" => Self::Name,
            "time" => Self::Time,
            _ => Self::Frecency,
        }
    }
}

impl FromStr for SortOrder {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "frecency" => Ok(Self::Frecency),
            "access" | "frequency" => Ok(Self::Access),
            "name" => Ok(Self::Name),
            "time" => Ok(Self::Time),
            _ => Err(()),
        }
    }
}

impl TrackedProject {
    /// Returns the stored rank, falling back to `access_count` for legacy entries.
    pub fn effective_rank(&self) -> f64 {
        if self.rank > 0.0 {
            self.rank
        } else {
            self.access_count.max(1) as f64
        }
    }

    /// Computes zoxide-style frecency score combining rank, recency decay, and star bonus.
    pub fn frecency_score(&self, now: DateTime<Utc>) -> f64 {
        let base_rank = self.effective_rank();
        let age_secs = (now - self.last_accessed).num_seconds().max(0);
        let recency_weight = if age_secs < 3600 {
            4.0
        } else if age_secs < 86400 {
            2.0
        } else if age_secs < 604_800 {
            0.5
        } else {
            0.25
        };
        let star_bonus = if self.starred { 1.5 } else { 1.0 };
        base_rank * recency_weight * star_bonus
    }
}

/// Sorts projects deterministically according to `order`, always breaking ties by native path.
pub fn sort_projects<'a>(
    projects: impl IntoIterator<Item = &'a TrackedProject>,
    order: SortOrder,
    now: DateTime<Utc>,
) -> Vec<&'a TrackedProject> {
    let mut items: Vec<&'a TrackedProject> = projects.into_iter().collect();
    match order {
        SortOrder::Access => {
            items.sort_by(|a, b| {
                b.access_count
                    .cmp(&a.access_count)
                    .then_with(|| b.last_accessed.cmp(&a.last_accessed))
                    .then_with(|| a.path.cmp(&b.path))
            });
        }
        SortOrder::Name => {
            items.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.path.cmp(&b.path)));
        }
        SortOrder::Time => {
            items.sort_by(|a, b| {
                b.last_accessed
                    .cmp(&a.last_accessed)
                    .then_with(|| a.path.cmp(&b.path))
            });
        }
        SortOrder::Frecency => {
            items.sort_by(|a, b| {
                b.frecency_score(now)
                    .total_cmp(&a.frecency_score(now))
                    .then_with(|| b.last_accessed.cmp(&a.last_accessed))
                    .then_with(|| a.path.cmp(&b.path))
            });
        }
    }
    items
}
