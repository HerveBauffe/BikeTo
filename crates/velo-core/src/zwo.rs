//! ZWO (Zwift workout XML) import and export.
//!
//! The parser is adapted from steffenr/zwo-trainer (MIT, see NOTICE). It is
//! lenient: element and attribute names are matched case-insensitively, power
//! given in percent (> 5) is converted to a fraction, stray `&` are escaped,
//! and unknown elements are ignored.

use std::fmt::{self, Write as _};

use crate::workout::{Block, BlockKind, Cue, RampRole, Sport, Workout};

/// Limits against broken or hostile files (`Repeat="1e9"`, `Duration="1e12"`).
/// One element lasts at most a day.
pub const MAX_ELEMENT_SECS: u32 = 86_400;
/// An `IntervalsT` repeats at most this many times.
pub const MAX_REPS: u32 = 1000;
/// Workouts longer than two days are rejected.
pub const MAX_WORKOUT_SECS: u32 = 2 * 86_400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZwoError {
    /// The XML could not be parsed.
    Xml(String),
    /// The document has no `<workout>` element.
    NoWorkout,
    /// The workout is longer than [`MAX_WORKOUT_SECS`].
    TooLong,
}

impl fmt::Display for ZwoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ZwoError::Xml(e) => write!(f, "invalid ZWO XML: {e}"),
            ZwoError::NoWorkout => f.write_str("not a ZWO workout: no <workout> element"),
            ZwoError::TooLong => f.write_str("workout is longer than 48 hours"),
        }
    }
}

impl std::error::Error for ZwoError {}

type Node<'a, 'i> = roxmltree::Node<'a, 'i>;

fn attr<'a>(n: &Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes()
        .find(|a| a.name().eq_ignore_ascii_case(name))
        .map(|a| a.value())
}

fn num(n: &Node, name: &str) -> Option<f64> {
    attr(n, name)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

/// Zwift stores power as a fraction of FTP; some third-party files use percent.
fn frac(n: &Node, names: &[&str]) -> Option<f64> {
    names
        .iter()
        .find_map(|k| num(n, k))
        .map(|v| if v > 5.0 { v / 100.0 } else { v })
}

fn dur(n: &Node, name: &str) -> u32 {
    num(n, name).map_or(0, |v| v.round().clamp(0.0, MAX_ELEMENT_SECS as f64) as u32)
}

fn rpm(v: f64) -> u16 {
    v.round().clamp(0.0, u16::MAX as f64) as u16
}

/// `Cadence`, or the midpoint of `CadenceLow`/`CadenceHigh`.
fn cadence_of(n: &Node) -> Option<u16> {
    let pos = |k| num(n, k).filter(|v| *v > 0.0);
    match (pos("Cadence"), pos("CadenceLow"), pos("CadenceHigh")) {
        (Some(c), _, _) => Some(rpm(c)),
        (None, Some(l), Some(h)) => Some(rpm((l + h) / 2.0)),
        (None, Some(c), None) | (None, None, Some(c)) => Some(rpm(c)),
        _ => None,
    }
}

fn is(n: &Node, tag: &str) -> bool {
    n.is_element() && n.tag_name().name().eq_ignore_ascii_case(tag)
}

fn child_text(root: &Node, tag: &str) -> String {
    root.children()
        .find(|c| is(c, tag))
        .map(|c| {
            c.descendants()
                .filter(|d| d.is_text())
                .filter_map(|d| d.text())
                .collect::<String>()
        })
        .map(|t| t.trim().to_string())
        .unwrap_or_default()
}

fn cue_of(n: &Node) -> Cue {
    Cue {
        offset_s: num(n, "timeoffset").unwrap_or(0.0).max(0.0),
        message: attr(n, "message").unwrap_or("").to_string(),
    }
}

/// Escapes stray `&` that do not start an entity (common in hand-made files).
fn sanitize(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len() + 16);
    for (i, ch) in xml.char_indices() {
        if ch == '&' {
            let rest = &xml[i + 1..];
            let entity = rest.find(';').is_some_and(|e| {
                e > 0
                    && e <= 8
                    && rest[..e]
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '#')
            });
            out.push_str(if entity { "&" } else { "&amp;" });
        } else {
            out.push(ch);
        }
    }
    out
}

/// Parses a ZWO document.
pub fn parse(xml: &str) -> Result<Workout, ZwoError> {
    let xml = xml.trim_start_matches('\u{feff}');
    match roxmltree::Document::parse(xml) {
        Ok(doc) => parse_doc(&doc),
        Err(first) => {
            let fixed = sanitize(xml);
            let doc =
                roxmltree::Document::parse(&fixed).map_err(|_| ZwoError::Xml(first.to_string()))?;
            parse_doc(&doc)
        }
    }
}

fn parse_doc(doc: &roxmltree::Document) -> Result<Workout, ZwoError> {
    let root = doc.root_element();
    let sport = match child_text(&root, "sportType").to_ascii_lowercase().as_str() {
        "run" => Sport::Run,
        _ => Sport::Bike,
    };
    let mut w = Workout {
        name: child_text(&root, "name"),
        author: child_text(&root, "author"),
        description: child_text(&root, "description"),
        sport,
        tags: root
            .descendants()
            .filter(|n| is(n, "tag"))
            .filter_map(|n| attr(&n, "name").map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect(),
        blocks: Vec::new(),
    };

    let body = if is(&root, "workout") {
        Some(root)
    } else {
        root.children().find(|c| is(c, "workout"))
    };
    let Some(body) = body else {
        return Err(ZwoError::NoWorkout);
    };

    let mut global_cues: Vec<Cue> = Vec::new();
    let mut total: u32 = 0;
    for el in body.children().filter(|c| c.is_element()) {
        let tag = el.tag_name().name().to_ascii_lowercase();
        if tag == "textevent" {
            global_cues.push(cue_of(&el));
            continue;
        }
        let kind = match tag.as_str() {
            "steadystate" | "solidstate" => BlockKind::Steady {
                duration_s: dur(&el, "Duration"),
                power: frac(&el, &["Power", "PowerLow", "PowerHigh"]).unwrap_or(0.0),
                cadence: cadence_of(&el),
            },
            "warmup" | "cooldown" | "ramp" => {
                // Zwift semantics: PowerLow is the start value, PowerHigh the end value.
                let start = frac(&el, &["PowerLow", "Power"]);
                let end = frac(&el, &["PowerHigh", "Power"]);
                BlockKind::Ramp {
                    role: match tag.as_str() {
                        "warmup" => RampRole::Warmup,
                        "cooldown" => RampRole::Cooldown,
                        _ => RampRole::Ramp,
                    },
                    duration_s: dur(&el, "Duration"),
                    power_start: start.or(end).unwrap_or(0.0),
                    power_end: end.or(start).unwrap_or(0.0),
                    cadence: cadence_of(&el),
                }
            }
            "intervalst" => BlockKind::Intervals {
                repeat: num(&el, "Repeat")
                    .map_or(1, |v| v.round().clamp(1.0, MAX_REPS as f64) as u32),
                on_duration_s: dur(&el, "OnDuration"),
                off_duration_s: dur(&el, "OffDuration"),
                on_power: frac(&el, &["OnPower", "PowerOnHigh", "PowerOnLow"]).unwrap_or(0.0),
                off_power: frac(&el, &["OffPower", "PowerOffHigh", "PowerOffLow"]).unwrap_or(0.0),
                on_cadence: cadence_of(&el),
                off_cadence: num(&el, "CadenceResting").filter(|v| *v > 0.0).map(rpm),
            },
            "freeride" => BlockKind::FreeRide {
                duration_s: dur(&el, "Duration"),
                cadence: cadence_of(&el),
            },
            "maxeffort" => BlockKind::MaxEffort {
                duration_s: dur(&el, "Duration"),
                cadence: cadence_of(&el),
            },
            _ => continue, // unknown element: ignore
        };
        let mut block = Block::new(kind);
        let d = block.duration_s() as f64;
        block.cues = el
            .children()
            .filter(|c| is(c, "textevent"))
            .map(|c| cue_of(&c))
            .filter(|c| c.offset_s < d)
            .collect();
        total = total.saturating_add(block.duration_s());
        if total > MAX_WORKOUT_SECS {
            return Err(ZwoError::TooLong);
        }
        w.blocks.push(block);
    }

    // Workout-level text events use absolute offsets: move them into the block they fall in.
    for g in global_cues {
        let mut start = 0.0;
        for b in &mut w.blocks {
            let end = start + b.duration_s() as f64;
            if g.offset_s < end {
                b.cues.push(Cue {
                    offset_s: g.offset_s - start,
                    message: g.message,
                });
                break;
            }
            start = end;
        }
    }
    for b in &mut w.blocks {
        b.cues.sort_by(|a, b| a.offset_s.total_cmp(&b.offset_s));
    }
    Ok(w)
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            _ => out.push(c),
        }
    }
    out
}

/// Escapes element text (newlines kept as-is).
fn esc_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Writes a workout as a ZWO document (Zwift-compatible element and attribute names).
pub fn write(w: &Workout) -> String {
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<workout_file>\n");
    let _ = writeln!(x, "    <author>{}</author>", esc_text(&w.author));
    let _ = writeln!(x, "    <name>{}</name>", esc_text(&w.name));
    let _ = writeln!(
        x,
        "    <description>{}</description>",
        esc_text(&w.description)
    );
    let sport = match w.sport {
        Sport::Bike => "bike",
        Sport::Run => "run",
    };
    let _ = writeln!(x, "    <sportType>{sport}</sportType>");
    if w.tags.is_empty() {
        x.push_str("    <tags/>\n");
    } else {
        x.push_str("    <tags>\n");
        for t in &w.tags {
            let _ = writeln!(x, "        <tag name=\"{}\"/>", esc(t));
        }
        x.push_str("    </tags>\n");
    }
    x.push_str("    <workout>\n");
    for b in &w.blocks {
        let cad = |c: Option<u16>| c.map(|c| format!(" Cadence=\"{c}\"")).unwrap_or_default();
        let (tag, attrs) = match b.kind {
            BlockKind::Steady {
                duration_s,
                power,
                cadence,
            } => (
                "SteadyState",
                format!(
                    "Duration=\"{duration_s}\" Power=\"{power}\"{}",
                    cad(cadence)
                ),
            ),
            BlockKind::Ramp {
                role,
                duration_s,
                power_start,
                power_end,
                cadence,
            } => (
                match role {
                    RampRole::Warmup => "Warmup",
                    RampRole::Cooldown => "Cooldown",
                    RampRole::Ramp => "Ramp",
                },
                format!(
                    "Duration=\"{duration_s}\" PowerLow=\"{power_start}\" PowerHigh=\"{power_end}\"{}",
                    cad(cadence)
                ),
            ),
            BlockKind::Intervals {
                repeat,
                on_duration_s,
                off_duration_s,
                on_power,
                off_power,
                on_cadence,
                off_cadence,
            } => (
                "IntervalsT",
                format!(
                    "Repeat=\"{repeat}\" OnDuration=\"{on_duration_s}\" OffDuration=\"{off_duration_s}\" \
                     OnPower=\"{on_power}\" OffPower=\"{off_power}\"{}{}",
                    cad(on_cadence),
                    off_cadence
                        .map(|c| format!(" CadenceResting=\"{c}\""))
                        .unwrap_or_default()
                ),
            ),
            BlockKind::FreeRide {
                duration_s,
                cadence,
            } => (
                "FreeRide",
                format!("Duration=\"{duration_s}\" FlatRoad=\"1\"{}", cad(cadence)),
            ),
            BlockKind::MaxEffort {
                duration_s,
                cadence,
            } => (
                "MaxEffort",
                format!("Duration=\"{duration_s}\"{}", cad(cadence)),
            ),
        };
        if b.cues.is_empty() {
            let _ = writeln!(x, "        <{tag} {attrs}/>");
        } else {
            let _ = writeln!(x, "        <{tag} {attrs}>");
            for c in &b.cues {
                let _ = writeln!(
                    x,
                    "            <textevent timeoffset=\"{}\" message=\"{}\"/>",
                    c.offset_s,
                    esc(&c.message)
                );
            }
            let _ = writeln!(x, "        </{tag}>");
        }
    }
    x.push_str("    </workout>\n</workout_file>\n");
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::Program;
    use crate::workout::SegmentKind;

    /// A realistic file in the style found in the wild: mixed attribute case,
    /// a workout-level text event, cadence ranges, percent power.
    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<workout_file>
    <author>WhatsOnZwift</author>
    <name>Over-Unders #3</name>
    <description>Threshold over-unders.
Stay seated.</description>
    <sportType>bike</sportType>
    <tags>
        <tag name="THRESHOLD"/>
        <tag name="intervals"/>
    </tags>
    <workout>
        <Warmup Duration="600" PowerLow="0.40" PowerHigh="0.75" pace="0">
            <textevent timeoffset="0" message="Easy spin to start"/>
            <textevent timeoffset="540" message="Almost there"/>
        </Warmup>
        <SteadyState Duration="60" Power="95" CadenceLow="85" CadenceHigh="95"/>
        <IntervalsT Repeat="3" OnDuration="120" OffDuration="60" OnPower="1.05" OffPower="0.9" Cadence="100" CadenceResting="85">
            <TextEvent TimeOffset="0" Message="Over!"/>
            <TextEvent TimeOffset="120" Message="Under"/>
            <TextEvent TimeOffset="400" Message="Last one"/>
        </IntervalsT>
        <textevent timeoffset="1200" message="Free ride now"/>
        <freeride duration="300" FlatRoad="1"/>
        <MaxEffort Duration="20"/>
        <Ramp Duration="120" PowerLow="0.5" PowerHigh="0.8"/>
        <Unknown Duration="999"/>
        <Cooldown Duration="300" PowerLow="0.65" PowerHigh="0.40"/>
    </workout>
</workout_file>
"#;

    #[test]
    fn parses_realistic_sample() {
        let w = parse(SAMPLE).unwrap();
        assert_eq!(w.name, "Over-Unders #3");
        assert_eq!(w.author, "WhatsOnZwift");
        assert_eq!(w.description, "Threshold over-unders.\nStay seated.");
        assert_eq!(w.sport, Sport::Bike);
        assert_eq!(w.tags, vec!["THRESHOLD", "intervals"]);
        assert_eq!(w.blocks.len(), 7);

        assert_eq!(
            w.blocks[0],
            Block::ramp(RampRole::Warmup, 600, 0.4, 0.75)
                .with_cue(0.0, "Easy spin to start")
                .with_cue(540.0, "Almost there")
        );
        // Percent power and cadence range midpoint.
        assert_eq!(w.blocks[1], Block::steady(60, 0.95).with_cadence(90));
        assert_eq!(
            w.blocks[2].kind,
            BlockKind::Intervals {
                repeat: 3,
                on_duration_s: 120,
                off_duration_s: 60,
                on_power: 1.05,
                off_power: 0.9,
                on_cadence: Some(100),
                off_cadence: Some(85),
            }
        );
        assert_eq!(w.blocks[2].cues.len(), 3);
        // Workout-level text event at 1200 s: 600 + 60 + 540 = 1200 is the free ride start.
        assert_eq!(
            w.blocks[3],
            Block::free_ride(300).with_cue(0.0, "Free ride now")
        );
        assert_eq!(w.blocks[4], Block::max_effort(20));
        assert_eq!(w.blocks[5], Block::ramp(RampRole::Ramp, 120, 0.5, 0.8));
        assert_eq!(w.blocks[6], Block::ramp(RampRole::Cooldown, 300, 0.65, 0.4));

        let tl = w.timeline();
        assert_eq!(
            tl.duration_s(),
            (600 + 60 + 3 * 180 + 300 + 20 + 120 + 300) as f64
        );
        assert_eq!(tl.segment_count(), 1 + 1 + 6 + 1 + 1 + 1 + 1);
        assert_eq!(tl.segments()[2].kind, SegmentKind::IntervalOn);
        assert_eq!(tl.power_at(660.0 + 130.0), Some(0.9));
        assert_eq!(tl.cadence_at(660.0 + 130.0), Some(85));
        assert_eq!(tl.power_at(1250.0), None);
        assert_eq!(
            tl.cues_between(1060.0, 1061.0),
            vec![(1060.0, "Last one".to_string())]
        );
        assert_eq!(
            tl.cues_between(1200.0, 1201.0),
            vec![(1200.0, "Free ride now".to_string())]
        );
    }

    #[test]
    fn round_trip() {
        let w = parse(SAMPLE).unwrap();
        let xml = write(&w);
        let back = parse(&xml).unwrap();
        assert_eq!(back, w);
        // Writing is stable.
        assert_eq!(write(&back), xml);
    }

    #[test]
    fn round_trip_awkward_values() {
        let w = Workout {
            name: "A & B <\"quotes\"> 'x'".into(),
            author: String::new(),
            description: "line1\nline2 & more".into(),
            sport: Sport::Run,
            tags: vec!["a&b".into()],
            blocks: vec![
                Block::steady(61, 0.333_333_333_333).with_cue(1.5, "multi\nline & \"q\""),
                Block::intervals(1, 30, 1.234, 0, 0.5),
                Block::ramp(RampRole::Ramp, 10, 0.9, 0.3).with_cadence(77),
                Block::max_effort(15).with_cadence(120),
                Block::free_ride(5).with_cadence(60),
            ],
        };
        assert_eq!(parse(&write(&w)).unwrap(), w);
        let empty = Workout {
            name: "empty".into(),
            ..Default::default()
        };
        assert_eq!(parse(&write(&empty)).unwrap(), empty);
    }

    #[test]
    fn lenient_attribute_names() {
        let w = parse(&body(
            r#"<steadystate duration="30" power="0.7" cadence="88"/>
               <SOLIDSTATE DURATION="10" POWERLOW="0.5"/>
               <SteadyState Duration="20" Power="1"/>
               <warmup Duration="60" powerlow="0.3" powerhigh="0.6"><TEXTEVENT TIMEOFFSET="5" MESSAGE="m"/></warmup>
               <IntervalsT repeat="2" onduration="10" offduration="5" PowerOnHigh="1.2" PowerOffLow="0.4"/>"#,
        ))
        .unwrap();
        assert_eq!(w.blocks[0], Block::steady(30, 0.7).with_cadence(88));
        assert_eq!(w.blocks[1], Block::steady(10, 0.5));
        assert_eq!(w.blocks[2], Block::steady(20, 1.0), "100 %, not 1 %");
        assert_eq!(
            w.blocks[3],
            Block::ramp(RampRole::Warmup, 60, 0.3, 0.6).with_cue(5.0, "m")
        );
        assert_eq!(w.blocks[4], Block::intervals(2, 10, 1.2, 5, 0.4));
    }

    #[test]
    fn cues_outside_their_block_are_dropped() {
        let w = parse(&body(
            r#"<SteadyState Duration="10" Power="0.5"><textevent timeoffset="10" message="late"/></SteadyState>
               <textevent timeoffset="99" message="after the end"/>"#,
        ))
        .unwrap();
        assert!(w.blocks[0].cues.is_empty());
    }

    #[test]
    fn tolerates_stray_ampersand_and_bom() {
        let src = format!(
            "\u{feff}{}",
            SAMPLE.replace("Over-Unders #3", "Fit & Fun &amp; more")
        );
        assert_eq!(parse(&src).unwrap().name, "Fit & Fun & more");
    }

    #[test]
    fn errors() {
        assert!(matches!(
            parse("<workout_file><name>x</name>"),
            Err(ZwoError::Xml(_))
        ));
        assert_eq!(
            parse("<workout_file><name>x</name></workout_file>"),
            Err(ZwoError::NoWorkout)
        );
        assert!(!ZwoError::TooLong.to_string().is_empty());
    }

    fn body(inner: &str) -> String {
        format!("<workout_file><name>X</name><workout>{inner}</workout></workout_file>")
    }

    #[test]
    fn huge_values_are_bounded() {
        let w = parse(&body(r#"<IntervalsT Repeat="1e9" OnDuration="1" OffDuration="1" OnPower="1" OffPower="0.5"/>"#)).unwrap();
        assert_eq!(w.timeline().segment_count(), 2 * MAX_REPS as usize);
        let w = parse(&body(r#"<SteadyState Duration="1e12" Power="0.6"/>"#)).unwrap();
        assert_eq!(w.total_duration_s(), MAX_ELEMENT_SECS);
        let w = parse(&body(r#"<SteadyState Duration="-5" Power="0.6"/>"#)).unwrap();
        assert_eq!(w.total_duration_s(), 0);
    }

    #[test]
    fn overlong_workout_is_rejected() {
        let day = r#"<SteadyState Duration="86400" Power="0.6"/>"#;
        assert!(parse(&body(&day.repeat(2))).is_ok());
        assert_eq!(parse(&body(&day.repeat(3))), Err(ZwoError::TooLong));
        let reps = r#"<IntervalsT Repeat="1000" OnDuration="86400" OffDuration="0" OnPower="1"/>"#;
        assert_eq!(parse(&body(reps)), Err(ZwoError::TooLong));
    }
}
