//! Paper presets and filtering by the active device profile.

use serde::{Deserialize, Serialize};

use crate::profile::DeviceProfile;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PaperProfile {
    pub id: String,
    pub name: String,
    pub paper_width_mm: f32,
    pub print_area_dots: u32,
    pub print_area_mm: f32,
    /// Horizontal offset of the printable area in printer dots; `None` = centred.
    pub offset_dots: Option<i32>,
    pub max_length_mm: Option<f32>,
    /// Empty means the preset is shared by every device profile.
    pub device_profiles: Vec<String>,
    pub builtin: bool,
}

impl Default for PaperProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            paper_width_mm: 57.0,
            print_area_dots: 384,
            print_area_mm: print_area_mm(384, 203.0),
            offset_dots: None,
            max_length_mm: None,
            device_profiles: Vec::new(),
            builtin: false,
        }
    }
}

impl PaperProfile {
    /// Constructor for user presets; printable width is derived from the DPI of
    /// the device profile this preset is intended for.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        paper_width_mm: f32,
        print_area_dots: u32,
        dpi: f32,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            paper_width_mm,
            print_area_dots,
            print_area_mm: print_area_mm(print_area_dots, dpi),
            ..Self::default()
        }
    }

    pub fn with_offset_dots(mut self, offset_dots: i32) -> Self {
        self.offset_dots = Some(offset_dots);
        self
    }

    pub fn with_max_length_mm(mut self, max_length_mm: f32) -> Self {
        self.max_length_mm = Some(max_length_mm);
        self
    }

    pub fn for_device(mut self, device_profile_id: impl Into<String>) -> Self {
        self.device_profiles.push(device_profile_id.into());
        self
    }
}

/// Converts a dot count to millimetres, rounded to one decimal place.
pub fn print_area_mm(dots: u32, dpi: f32) -> f32 {
    if dpi <= 0.0 {
        return 0.0;
    }
    let mm = dots as f32 / (dpi / 25.4);
    (mm * 10.0).round() / 10.0
}

fn preset(id: &str, name: &str, paper_width_mm: f32, print_area_dots: u32) -> PaperProfile {
    PaperProfile {
        id: id.to_string(),
        name: name.to_string(),
        paper_width_mm,
        print_area_dots,
        print_area_mm: print_area_mm(print_area_dots, 203.0),
        builtin: true,
        ..PaperProfile::default()
    }
}

pub fn builtin_paper_profiles() -> Vec<PaperProfile> {
    vec![
        preset("paper-57", "57 мм (стандарт)", 57.0, 384),
        preset("paper-40", "40 мм", 40.0, 256),
        preset("paper-30", "30 мм", 30.0, 192),
    ]
}

pub fn default_paper_profile() -> PaperProfile {
    builtin_paper_profiles().remove(0)
}

/// Shared presets plus presets bound to the given device. Later entries (user
/// presets) override built-ins with the same id.
pub fn papers_for_device(
    profiles: &[DeviceProfile],
    papers: &[PaperProfile],
    device_profile_id: &str,
) -> Vec<PaperProfile> {
    // Presets bound to a profile that no longer exists are not offered anywhere.
    let profile_known = profiles
        .iter()
        .any(|profile| profile.id.eq_ignore_ascii_case(device_profile_id));
    let mut result: Vec<PaperProfile> = Vec::new();
    for paper in papers {
        let shared = paper.device_profiles.is_empty();
        let bound = paper
            .device_profiles
            .iter()
            .any(|id| id.eq_ignore_ascii_case(device_profile_id));
        if !shared && (!bound || !profile_known) {
            continue;
        }
        match result
            .iter()
            .position(|p| p.id.eq_ignore_ascii_case(&paper.id))
        {
            Some(index) => result[index] = paper.clone(),
            None => result.push(paper.clone()),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::builtin_device_profiles;

    #[test]
    fn builtin_paper_dimensions_match_specification() {
        let papers = builtin_paper_profiles();
        assert_eq!(papers.len(), 3);
        assert_eq!(papers[0].id, "paper-57");
        assert_eq!(papers[0].paper_width_mm, 57.0);
        assert_eq!(papers[0].print_area_dots, 384);
        assert_eq!(papers[0].print_area_mm, 48.0);
        assert_eq!(papers[1].id, "paper-40");
        assert_eq!(papers[1].print_area_dots, 256);
        assert_eq!(papers[1].print_area_mm, 32.0);
        assert_eq!(papers[2].id, "paper-30");
        assert_eq!(papers[2].print_area_dots, 192);
        assert_eq!(papers[2].print_area_mm, 24.0);
        assert!(papers.iter().all(|p| p.builtin && p.offset_dots.is_none()));
        assert_eq!(default_paper_profile().id, "paper-57");
    }

    #[test]
    fn print_area_mm_is_rounded_to_one_decimal() {
        assert_eq!(print_area_mm(384, 203.0), 48.0);
        assert_eq!(print_area_mm(384, 192.0), 50.8);
        assert_eq!(print_area_mm(100, 0.0), 0.0);
    }

    #[test]
    fn custom_preset_can_be_constructed_and_configured() {
        let paper = PaperProfile::new("paper-80", "80 мм", 80.0, 640, 203.0)
            .with_offset_dots(-4)
            .with_max_length_mm(1000.0)
            .for_device("yhk-e19a");
        assert_eq!(paper.id, "paper-80");
        assert!(!paper.builtin);
        assert_eq!(paper.print_area_dots, 640);
        assert_eq!(paper.print_area_mm, 80.1);
        assert_eq!(paper.offset_dots, Some(-4));
        assert_eq!(paper.max_length_mm, Some(1000.0));
        assert_eq!(paper.device_profiles, vec!["yhk-e19a"]);
    }

    #[test]
    fn papers_for_device_keeps_shared_and_bound_presets() {
        let profiles = crate::profile::builtin_device_profiles();
        let mut papers = builtin_paper_profiles();
        papers.push(
            PaperProfile::new("paper-narrow", "Узкая", 25.0, 128, 203.0).for_device("yhk-e19a"),
        );
        papers.push(
            PaperProfile::new("paper-other", "Другая", 76.0, 576, 203.0).for_device("other-device"),
        );
        let visible = papers_for_device(&profiles, &papers, "yhk-e19a");
        let ids: Vec<_> = visible.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["paper-57", "paper-40", "paper-30", "paper-narrow"]
        );

        let generic = papers_for_device(&profiles, &papers, "generic-yhk");
        assert!(generic.iter().all(|p| p.device_profiles.is_empty()));
    }

    #[test]
    fn presets_bound_to_removed_profiles_are_hidden() {
        let profiles = builtin_device_profiles();
        let papers = vec![
            builtin_paper_profiles()[0].clone(),
            PaperProfile::new("stale", "Устаревшая", 30.0, 192, 203.0)
                .for_device("deleted-profile"),
        ];
        let visible = papers_for_device(&profiles, &papers, "deleted-profile");
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, "paper-57");
    }

    #[test]
    fn later_preset_overrides_builtin_with_same_id() {
        let papers = builtin_paper_profiles();
        let mut custom = papers.clone();
        custom.push(PaperProfile::new("paper-30", "Моя 30 мм", 30.0, 200, 203.0));
        let filtered = papers_for_device(&[], &custom, "yhk-e19a");
        assert_eq!(filtered.len(), 3);
        assert_eq!(filtered[2].name, "Моя 30 мм");
        assert_eq!(filtered[2].print_area_dots, 200);
    }
}
