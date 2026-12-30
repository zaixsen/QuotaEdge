//! Parse only an explicit reset time written by the source author. A watch's
//! expiration, tracker forecast and the text of a quoted user are not evidence.
use super::{source_id, Value};

const DAY: i64 = 86400;

pub(super) struct Post {
    pub posted: i64,
    text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Timing {
    pub at: i64,
    pub by: bool,
}

impl Post {
    pub fn read(item: &Value, at: i64) -> Option<Self> {
        let author = item["source"]["author"]
            .as_str()
            .or_else(|| item["author"].as_str())?;
        if author != "thsottiaux"
            || item["reset_type"] != "full"
            || item.get("scope").is_some_and(|s| s != "all")
            || matches!(
                item["status"].as_str(),
                Some("cancelled" | "canceled" | "completed" | "expired")
            )
        {
            return None;
        }
        let id = source_id(item)?.parse::<u64>().ok()?;
        // X snowflake time, not the often later tracker observation time.
        let posted = (((id >> 22) + 1_288_834_974_657) / 1000) as i64;
        if posted > at || at - posted > 2 * DAY {
            return None;
        }
        let text = item["text"]
            .as_str()?
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        if text.contains('?')
            || text.split(|c: char| !c.is_ascii_alphabetic()).any(|w| {
                matches!(
                    w,
                    "not"
                        | "no"
                        | "never"
                        | "won"
                        | "might"
                        | "maybe"
                        | "cancelled"
                        | "canceled"
                        | "delayed"
                        | "postponed"
                        | "banked"
                        | "cards"
                        | "card"
                        | "if"
                        | "unlikely"
                        | "possibly"
                )
            })
        {
            return None;
        }
        Some(Self { posted, text })
    }
    // Explicit completion time of the current rollout. Never turn this into
    // a new spending deadline when it appears on an already recorded reset.
    pub fn rollout(&self) -> Option<Timing> {
        self.find(&[
            "will be propagated by ",
            "will propagate by ",
            "fully propagated by ",
            "should be propagated by ",
            "rolling out by ",
            "will be rolled out by ",
            "rollout complete by ",
            "will be fully rolled out by ",
        ])
    }
    pub fn last_for_now(&self) -> bool {
        [
            "last one for a bit",
            "last reset for a bit",
            "last one for a while",
            "last reset for a while",
        ]
        .iter()
        .any(|s| self.text.contains(s))
    }
    // A commitment can be unambiguous without specifying a clock. Never
    // synthesize a deadline from "tomorrow" or from a watch's expiry.
    pub fn promised(&self) -> bool {
        // Never turn an expired or unparseable clock into a fresh promise.
        if self.last_for_now()
            || self.text.contains("yesterday")
            || self.text.contains("last week")
            || self
                .text
                .split_whitespace()
                .any(|w| !w.starts_with('@') && w.bytes().any(|b| b.is_ascii_digit()))
        {
            return false;
        }
        let words = self.text.replace('’', "'");
        [
            "we will reset",
            "we'll reset",
            "we are going to reset",
            "we're going to reset",
            "we will do another reset",
            "we'll do another reset",
            "another reset is coming",
            "there will be another reset",
            "we will give everyone a reset",
            "we'll give everyone a reset",
        ]
        .iter()
        .any(|phrase| {
            words.split_once(phrase).is_some_and(|(before, after)| {
                (before.is_empty() || before.ends_with(' '))
                    && matches!(
                        after.trim().trim_end_matches(['.', '!', ',']),
                        "" | "again"
                            | "again tomorrow"
                            | "again today"
                            | "tomorrow"
                            | "today"
                            | "soon"
                            | "again soon"
                            | "later today"
                            | "again later today"
                            | "everyone"
                            | "everyone tomorrow"
                    )
            })
        })
    }
    // In a past reset's post, require a distinct additional reset.
    pub fn next(&self) -> Option<Timing> {
        let text = &self.text;
        if text.matches("tomorrow").count() != 1 {
            return None;
        }
        let (_, rest) = text.split_once("tomorrow")?;
        let rest = rest.trim_start_matches([',', ' ']);
        let another = [
            "there is another one",
            "there is another reset",
            "another reset",
            "another one",
            "there will be another reset",
            "there will be another one",
        ]
        .iter()
        .any(|prefix| {
            rest.strip_prefix(prefix)
                .is_some_and(|tail| tail.starts_with(' ') || tail.starts_with('.'))
        });
        if !another {
            return None;
        }
        let (lead, time, by) = rest
            .split_once("by ")
            .map(|(a, b)| (a, b, true))
            .or_else(|| rest.split_once("at ").map(|(a, b)| (a, b, false)))?;
        let lead = lead.trim_end();
        if lead.len() > 140
            || !(lead.ends_with("another reset")
                || lead.ends_with("another one")
                || lead.ends_with(" lands")
                || lead.ends_with(" landing")
                || lead.ends_with(" land"))
        {
            return None;
        }
        self.clock(time, true, by)
    }
    // For an active signal with no structured timestamp, require an explicit
    // scheduling verb in the author's own text, not merely a clock in context.
    pub fn schedule(&self) -> Option<Timing> {
        self.next().or_else(|| {
            self.find(&[
                "reset by ",
                "reset at ",
                "reset lands by ",
                "reset lands at ",
                "reset landing by ",
                "reset landing at ",
                "reset will land by ",
                "reset will land at ",
                "reset today by ",
                "reset today at ",
                "reset tomorrow by ",
                "reset tomorrow at ",
                "reset landing tomorrow by ",
                "reset landing tomorrow at ",
                "reset will be live by ",
                "reset will be live at ",
                "reset is scheduled for ",
            ])
        })
    }
    fn find(&self, phrases: &[&str]) -> Option<Timing> {
        let mut found = None;
        for phrase in phrases {
            for (idx, _) in self.text.match_indices(phrase) {
                if idx > 0 && self.text.as_bytes()[idx - 1].is_ascii_alphabetic() {
                    continue;
                }
                let lead = &self.text[..idx + phrase.len()];
                let sentence = lead.rsplit(['.', '!', ';']).next()?;
                let tomorrow = sentence
                    .split_whitespace()
                    .any(|s| s.trim_matches(',') == "tomorrow");
                let mark =
                    self.clock(&self.text[lead.len()..], tomorrow, phrase.ends_with("by "))?;
                if found.is_some_and(|other| other != mark) {
                    return None;
                }
                found = Some(mark);
            }
        }
        found
    }
    fn clock(&self, tail: &str, tomorrow: bool, by: bool) -> Option<Timing> {
        let mut tokens = tail.split_whitespace();
        let mut digits = tokens.next()?;
        let mut zone = tokens.next()?;
        let marker = if let Some(raw) = digits
            .strip_suffix("am")
            .or_else(|| digits.strip_suffix("pm"))
        {
            let suffix = &digits[raw.len()..];
            digits = raw;
            Some(suffix)
        } else if matches!(zone, "am" | "pm") {
            let marker = zone;
            zone = tokens.next()?;
            Some(marker)
        } else {
            None
        };
        let offset = match zone.trim_end_matches(['.', ',', '!', ')', ';']) {
            "pst" => -8 * 3600,
            "pdt" => -7 * 3600,
            "utc" | "gmt" => 0,
            _ => return None,
        };
        let (h, m) = match digits.split_once(':') {
            Some(parts) => parts,
            None if marker.is_some() => (digits, "00"),
            _ => return None,
        };
        if h.len() > 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
            return None;
        }
        let h = h.parse::<i64>().ok()?;
        let m = m.parse::<i64>().ok()?;
        if m >= 60 {
            return None;
        }
        let hour = match marker {
            Some(s) if (1..=12).contains(&h) => h % 12 + if s == "pm" { 12 } else { 0 },
            None if h < 24 => h,
            _ => return None,
        };
        let following = if zone.ends_with(['.', '!', ';']) {
            ""
        } else {
            tokens
                .next()
                .unwrap_or("")
                .trim_end_matches(['.', ',', '!'])
        };
        if matches!(following, "or" | "instead" | "next" | "on" | "yesterday") {
            return None;
        }
        let tomorrow = tomorrow || following == "tomorrow";
        let date = (self.posted + offset).div_euclid(DAY) + i64::from(tomorrow);
        let at = date * DAY + hour * 3600 + m * 60 - offset;
        // A clock already past on the post date cannot roll forward by itself.
        (at > self.posted).then_some(Timing { at, by })
    }
}
