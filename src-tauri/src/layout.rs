//! Display-only indicators of a page and the grid geometry shared with buttons.
//!
//! An indicator only shows a sensor value. It carries no action, command, path or argument, and
//! the "press button" path never looks at indicators (see `Config::find_button`).

use crate::sensors::catalog::{SensorId, SensorKind};
use serde::{Deserialize, Deserializer, Serialize};

/// Longest indicator label, in characters.
pub const MAX_LABEL_CHARS: usize = 24;
/// Longest indicator unit, in characters.
pub const MAX_UNIT_CHARS: usize = 6;
/// Most elements (buttons and indicators together) on one page.
pub const MAX_ELEMENTS_PER_PAGE: usize = 64;

/// How an indicator draws its sensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IndicatorStyle {
    /// Analog dial with a needle.
    Needle,
    Ring,
    Leds,
    /// Large number.
    Number,
    /// Compact number.
    Text,
    Bar,
    /// Sparkline of the last values.
    Graph,
    /// One bar per CPU thread.
    Cores,
    /// GPU limit badges.
    Limits,
}

impl IndicatorStyle {
    /// Smallest `(w, h)` in cells at which the style is readable.
    pub fn min_size(self) -> (u8, u8) {
        match self {
            Self::Needle => (2, 2),
            Self::Ring | Self::Number | Self::Text | Self::Bar => (1, 1),
            Self::Leds | Self::Graph | Self::Cores | Self::Limits => (2, 1),
        }
    }

    /// Kind of sensor the style can draw.
    pub fn sensor_kind(self) -> SensorKind {
        match self {
            Self::Cores => SensorKind::Multi,
            Self::Limits => SensorKind::Flags,
            _ => SensorKind::Num,
        }
    }

    fn takes_orientation(self) -> bool {
        matches!(self, Self::Bar | Self::Leds)
    }

    fn takes_secondary(self) -> bool {
        matches!(self, Self::Number | Self::Text)
    }

    fn takes_subtitle(self) -> bool {
        matches!(self, Self::Number | Self::Text | Self::Needle)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    Horizontal,
    Vertical,
}

/// Where a dial shows the load next to the needle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoadMode {
    Bar,
    Arc,
    Mini,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Load {
    pub mode: LoadMode,
    pub sensor: SensorId,
}

/// Largest absolute value of an indicator's minimum or maximum.
pub const MAX_RANGE_BOUND: f64 = 1e9;

fn default_max() -> f64 {
    100.0
}

/// A read-only element of a page. Positions are grid cells, zero based.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Indicator {
    /// Unique across every button and indicator of the config.
    pub id: String,
    pub style: IndicatorStyle,
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
    pub sensor: SensorId,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub min: f64,
    #[serde(default = "default_max")]
    pub max: f64,
    /// Amber zone start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warn_from: Option<f64>,
    /// Red zone start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub red_from: Option<f64>,
    /// `#rgb` or `#rrggbb`; `None` uses the theme accent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Bars and LEDs only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<Orientation>,
    /// Needle only; `None` shows no load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load: Option<Load>,
    /// Second number drawn next to the main one (number and text styles).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary: Option<SensorId>,
    /// Text sensor drawn under the label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<SensorId>,
    /// The stored entry could not be read; the sanitizer drops it (and the strict check
    /// refuses the config). Never serialized.
    #[serde(skip)]
    pub unreadable: bool,
}

impl Indicator {
    fn placeholder(id: String) -> Self {
        Self {
            id,
            style: IndicatorStyle::Number,
            x: 0,
            y: 0,
            w: 1,
            h: 1,
            sensor: SensorId::GpuTemp,
            label: String::new(),
            unit: String::new(),
            min: 0.0,
            max: 100.0,
            warn_from: None,
            red_from: None,
            color: None,
            orientation: None,
            load: None,
            secondary: None,
            subtitle: None,
            unreadable: true,
        }
    }

    pub fn rect(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            w: self.w,
            h: self.h,
        }
    }

    /// Fixes what can be fixed (reporting each fix in `issues`) and returns `false` when the
    /// indicator cannot work and must be dropped. Geometry against the grid is checked by the
    /// caller.
    pub fn sanitize(&mut self, issues: &mut Vec<String>) -> bool {
        let id = self.id.clone();
        let mut note = |text: &str| issues.push(format!("indicator \"{id}\": {text}"));
        if self.unreadable {
            note("unreadable entry (unknown style or sensor, or a missing field)");
            return false;
        }
        let (min_w, min_h) = self.style.min_size();
        if self.w < min_w || self.h < min_h {
            note(&format!(
                "too small for this style (minimum {min_w}x{min_h})"
            ));
            return false;
        }
        if self.sensor.kind() != self.style.sensor_kind() {
            note("the sensor cannot be drawn with this style");
            return false;
        }
        if !(self.min.is_finite() && self.max.is_finite() && self.min < self.max) {
            note("the minimum must be lower than the maximum");
            return false;
        }
        if self.min.abs() > MAX_RANGE_BOUND || self.max.abs() > MAX_RANGE_BOUND {
            note("the range is too large");
            return false;
        }
        let (min, max) = (self.min, self.max);
        let in_range = |v: f64| v.is_finite() && (min..=max).contains(&v);
        if self.warn_from.is_some_and(|v| !in_range(v)) {
            note("the warning zone is outside the range");
            self.warn_from = None;
        }
        if self.red_from.is_some_and(|v| !in_range(v)) {
            note("the red zone is outside the range");
            self.red_from = None;
        }
        if let (Some(warn), Some(red)) = (self.warn_from, self.red_from)
            && warn >= red
        {
            note("the warning zone must start below the red zone");
            self.warn_from = None;
        }
        if self.color.as_deref().is_some_and(|c| !valid_color(c)) {
            note("the color must look like #rgb or #rrggbb");
            self.color = None;
        }
        if self.label.chars().count() > MAX_LABEL_CHARS {
            note("the label is too long");
            self.label = self.label.chars().take(MAX_LABEL_CHARS).collect();
        }
        if self.unit.chars().count() > MAX_UNIT_CHARS {
            note("the unit is too long");
            self.unit = self.unit.chars().take(MAX_UNIT_CHARS).collect();
        }
        // Options that do not apply to the style are simply cleared: they only draw things.
        if !self.style.takes_orientation() {
            self.orientation = None;
        }
        if self.style != IndicatorStyle::Needle {
            self.load = None;
        }
        if !self.style.takes_secondary() {
            self.secondary = None;
        }
        if !self.style.takes_subtitle() {
            self.subtitle = None;
        }
        if self
            .load
            .is_some_and(|l| l.sensor.kind() != SensorKind::Num)
        {
            note("the load sensor must be a number");
            self.load = None;
        }
        if self.secondary.is_some_and(|s| s.kind() != SensorKind::Num) {
            note("the secondary value must be a number sensor");
            self.secondary = None;
        }
        if self.subtitle.is_some_and(|s| s.kind() != SensorKind::Text) {
            note("the subtitle must be a text sensor");
            self.subtitle = None;
        }
        true
    }
}

/// `#rgb` or `#rrggbb`.
pub fn valid_color(color: &str) -> bool {
    let digits = color.strip_prefix('#').unwrap_or("");
    matches!(digits.len(), 3 | 6) && digits.chars().all(|c| c.is_ascii_hexdigit())
}

/// Cells covered by an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
}

impl Rect {
    /// Whether the rectangle is non-empty and inside a `columns` x `rows` grid.
    pub fn fits(self, columns: u8, rows: u8) -> bool {
        self.w >= 1
            && self.h >= 1
            && u16::from(self.x) + u16::from(self.w) <= u16::from(columns)
            && u16::from(self.y) + u16::from(self.h) <= u16::from(rows)
    }

    pub fn overlaps(self, other: Rect) -> bool {
        let (ax, ay, bx, by) = (
            u16::from(self.x),
            u16::from(self.y),
            u16::from(other.x),
            u16::from(other.y),
        );
        ax < bx + u16::from(other.w)
            && bx < ax + u16::from(self.w)
            && ay < by + u16::from(other.h)
            && by < ay + u16::from(self.h)
    }
}

/// Reads a list of indicators, keeping an unreadable entry as a placeholder the sanitizer
/// reports and drops, so one bad entry never resets the whole config. A `null` or a value that
/// is not a list becomes one such placeholder too (never a parse failure that would reset the
/// config and let the next save overwrite the user's buttons).
pub fn lenient_indicators<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<Indicator>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    let serde_json::Value::Array(values) = value else {
        eprintln!("sidedeck: \"indicators\" is not a list and was ignored");
        return Ok(vec![Indicator::placeholder(String::new())]);
    };
    Ok(values
        .into_iter()
        .map(|v| {
            let id = v
                .get("id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            serde_json::from_value::<Indicator>(v).unwrap_or_else(|e| {
                // Only the error category: the message may quote values from the file.
                eprintln!(
                    "sidedeck: indicator \"{id}\" is unreadable ({:?})",
                    e.classify()
                );
                Indicator::placeholder(id)
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Indicator {
        serde_json::from_str(json).unwrap()
    }

    fn gauge() -> Indicator {
        parse(
            r#"{"id":"g","style":"needle","x":0,"y":0,"w":4,"h":3,"sensor":"gpu.temp",
                "label":"GPU","unit":"C","min":0,"max":100,"redFrom":85,
                "load":{"mode":"bar","sensor":"gpu.load"},"subtitle":"gpu.name"}"#,
        )
    }

    fn check(i: &mut Indicator) -> (bool, Vec<String>) {
        let mut issues = Vec::new();
        let ok = i.sanitize(&mut issues);
        (ok, issues)
    }

    #[test]
    fn a_valid_gauge_passes_untouched() {
        let mut i = gauge();
        let before = i.clone();
        assert_eq!(check(&mut i), (true, vec![]));
        assert_eq!(i, before);
    }

    #[test]
    fn unknown_fields_make_an_entry_unreadable() {
        // An indicator can never carry an action, command, path or argument.
        let mut i = gauge();
        let mut json = serde_json::to_value(&i).unwrap();
        json["action"] = serde_json::json!({"kind":"launch","target":"calc.exe"});
        assert!(serde_json::from_value::<Indicator>(json).is_err());
        assert!(check(&mut i).0);
    }

    #[test]
    fn rect_geometry() {
        let r = |x, y, w, h| Rect { x, y, w, h };
        assert!(r(0, 0, 12, 6).fits(12, 6));
        assert!(!r(1, 0, 12, 6).fits(12, 6));
        assert!(!r(0, 0, 0, 1).fits(12, 6));
        assert!(!r(255, 0, 255, 1).fits(12, 6));
        assert!(r(0, 0, 2, 2).overlaps(r(1, 1, 2, 2)));
        assert!(!r(0, 0, 2, 2).overlaps(r(2, 0, 2, 2)));
        assert!(!r(0, 0, 2, 2).overlaps(r(0, 2, 2, 2)));
    }

    #[test]
    fn size_range_and_kind_errors_drop_the_indicator() {
        let mut small = gauge();
        small.w = 1;
        assert!(!check(&mut small).0);

        let mut flat = gauge();
        flat.min = 100.0;
        assert!(!check(&mut flat).0);

        let mut nan = gauge();
        nan.max = f64::NAN;
        assert!(!check(&mut nan).0);

        let mut wrong = gauge();
        wrong.sensor = SensorId::CpuCores;
        assert!(!check(&mut wrong).0);

        let mut limits = gauge();
        limits.style = IndicatorStyle::Limits;
        limits.sensor = SensorId::GpuLimits;
        assert!(check(&mut limits).0);
        limits.sensor = SensorId::GpuTemp;
        assert!(!check(&mut limits).0);
    }

    #[test]
    fn zones_colors_and_texts_are_fixed_with_an_issue() {
        let mut i = gauge();
        i.warn_from = Some(120.0);
        i.red_from = Some(-1.0);
        i.color = Some("orange".into());
        i.label = "x".repeat(30);
        i.unit = "unitunit".into();
        let (ok, issues) = check(&mut i);
        assert!(ok);
        assert_eq!(issues.len(), 5, "{issues:?}");
        assert_eq!((i.warn_from, i.red_from, i.color), (None, None, None));
        assert_eq!(i.label.chars().count(), MAX_LABEL_CHARS);
        assert_eq!(i.unit.chars().count(), MAX_UNIT_CHARS);

        let mut backwards = gauge();
        backwards.warn_from = Some(90.0);
        backwards.red_from = Some(80.0);
        let (ok, issues) = check(&mut backwards);
        assert!(ok && issues.len() == 1);
        assert_eq!(
            (backwards.warn_from, backwards.red_from),
            (None, Some(80.0))
        );
    }

    #[test]
    fn options_that_do_not_apply_are_cleared_quietly() {
        let mut i = gauge();
        i.style = IndicatorStyle::Bar;
        i.secondary = Some(SensorId::GpuFanRpm);
        i.orientation = Some(Orientation::Vertical);
        assert_eq!(check(&mut i), (true, vec![]));
        assert!(i.load.is_none() && i.subtitle.is_none() && i.secondary.is_none());
        assert_eq!(i.orientation, Some(Orientation::Vertical));
    }

    #[test]
    fn secondary_and_subtitle_need_the_right_sensor_kind() {
        let mut i = gauge();
        i.style = IndicatorStyle::Number;
        i.secondary = Some(SensorId::GpuName);
        i.subtitle = Some(SensorId::GpuTemp);
        i.load = None;
        let (ok, issues) = check(&mut i);
        assert!(ok && issues.len() == 2, "{issues:?}");
        assert!(i.secondary.is_none() && i.subtitle.is_none());
    }

    #[test]
    fn a_null_or_non_list_is_one_unreadable_entry_not_a_parse_failure() {
        #[derive(Deserialize)]
        struct Holder {
            #[serde(default, deserialize_with = "lenient_indicators")]
            list: Vec<Indicator>,
        }
        for bad in [
            r#"{"list":null}"#,
            r#"{"list":"x"}"#,
            r#"{"list":{"a":1}}"#,
            r#"{"list":7}"#,
        ] {
            let holder: Holder = serde_json::from_str(bad).unwrap();
            assert_eq!(holder.list.len(), 1, "{bad}");
            assert!(holder.list[0].unreadable);
            assert!(!check(&mut holder.list[0].clone()).0);
        }
        let none: Holder = serde_json::from_str("{}").unwrap();
        assert!(none.list.is_empty());
    }

    #[test]
    fn load_rejects_unknown_fields() {
        let mut json = serde_json::to_value(gauge()).unwrap();
        json["load"]["command"] = "calc.exe".into();
        assert!(serde_json::from_value::<Indicator>(json).is_err());
    }

    #[test]
    fn unreadable_entries_survive_parsing_as_placeholders() {
        #[derive(Deserialize)]
        struct Holder {
            #[serde(deserialize_with = "lenient_indicators")]
            list: Vec<Indicator>,
        }
        let holder: Holder = serde_json::from_str(
            r#"{"list":[
              {"id":"ok","style":"ring","x":0,"y":0,"w":1,"h":1,"sensor":"gpu.temp"},
              {"id":"bad-sensor","style":"ring","x":0,"y":0,"w":1,"h":1,"sensor":"nope"},
              {"id":"bad-style","style":"explode","x":0,"y":0,"w":1,"h":1,"sensor":"ram"},
              5]}"#,
        )
        .unwrap();
        assert_eq!(holder.list.len(), 4);
        assert!(!holder.list[0].unreadable);
        assert!(holder.list[1].unreadable && holder.list[1].id == "bad-sensor");
        assert!(holder.list[2].unreadable);
        assert!(holder.list[3].unreadable && holder.list[3].id.is_empty());
        let mut placeholder = holder.list[1].clone();
        assert!(!check(&mut placeholder).0);
    }

    #[test]
    fn serialized_indicators_carry_only_display_fields() {
        let mut i = gauge();
        i.warn_from = Some(70.0);
        i.color = Some("#fff".into());
        i.orientation = Some(Orientation::Horizontal);
        i.secondary = Some(SensorId::GpuFanRpm);
        let json = serde_json::to_value(&i).unwrap();
        let allowed = [
            "id",
            "style",
            "x",
            "y",
            "w",
            "h",
            "sensor",
            "label",
            "unit",
            "min",
            "max",
            "warnFrom",
            "redFrom",
            "color",
            "orientation",
            "load",
            "secondary",
            "subtitle",
        ];
        for key in json.as_object().unwrap().keys() {
            assert!(allowed.contains(&key.as_str()), "unexpected field {key}");
        }
    }
}
