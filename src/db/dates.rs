use std::sync::OnceLock;
use regex::Regex;

#[derive(Clone, Debug, Default)]
pub struct ParsedDate {
    pub year: Option<String>,
    pub month: Option<String>,
    pub day: Option<String>,
}

const MONTHS: [&str; 12] = [
    "january", "february", "march", "april", "may", "june",
    "july", "august", "september", "october", "november", "december",
];

pub const MONTH_NAMES: [&str; 12] = [
    "January", "February", "March", "April", "May", "June",
    "July", "August", "September", "October", "November", "December",
];

fn re_year() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\d{4}$").unwrap())
}

fn re_month_year() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([a-z]+)\s+(\d{4})$").unwrap())
}

fn re_day_month() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d{1,2})(?:st|nd|rd|th)?\s*([a-z]+)$").unwrap())
}

fn re_month_day() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([a-z]+)\s*(\d{1,2})(?:st|nd|rd|th)?$").unwrap())
}

fn re_dmy() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d{2})[-/.](\d{2})[-/.](\d{4})$").unwrap())
}

fn re_ymd() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d{4})[-/.](\d{2})[-/.](\d{2})$").unwrap())
}

fn re_compact() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d{2})(\d{2})(\d{2})$").unwrap())
}

fn re_day_only() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d{1,2})(?:st|nd|rd|th)?$").unwrap())
}

pub fn parse_smart_dates(query: &str) -> Vec<ParsedDate> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }

    let mut results = Vec::new();

    if re_year().is_match(&q) {
        results.push(ParsedDate {
            year: Some(q.clone()),
            ..Default::default()
        });
    }

    if q.chars().all(|c| c.is_ascii_alphabetic()) {
        for (i, m) in MONTHS.iter().enumerate() {
            if m.starts_with(&q) {
                results.push(ParsedDate {
                    month: Some(format!("{:02}", i + 1)),
                    ..Default::default()
                });
            }
        }
    }

    if !results.is_empty() {
        return results;
    }

    if let Some(caps) = re_month_year().captures(&q) {
        let m_str = &caps[1];
        let y_str = &caps[2];
        for (i, m) in MONTHS.iter().enumerate() {
            if m.starts_with(m_str) {
                results.push(ParsedDate {
                    year: Some(y_str.to_string()),
                    month: Some(format!("{:02}", i + 1)),
                    day: None,
                });
                return results;
            }
        }
    }

    let (d_opt, m_opt) = if let Some(caps) = re_day_month().captures(&q) {
        (Some(caps[1].to_string()), Some(caps[2].to_string()))
    } else if let Some(caps) = re_month_day().captures(&q) {
        (Some(caps[2].to_string()), Some(caps[1].to_string()))
    } else {
        (None, None)
    };

    if let (Some(d_raw), Some(m_raw)) = (d_opt, m_opt) {
        if let Ok(d_num) = d_raw.parse::<u32>() {
            if (1..=31).contains(&d_num) {
                let d_fmt = format!("{:02}", d_num);
                for (i, m) in MONTHS.iter().enumerate() {
                    if m.starts_with(&m_raw) {
                        results.push(ParsedDate {
                            year: None,
                            month: Some(format!("{:02}", i + 1)),
                            day: Some(d_fmt.clone()),
                        });
                    }
                }
            }
        }
    }

    if !results.is_empty() {
        return results;
    }

    if let Some(caps) = re_dmy().captures(&q) {
        results.push(ParsedDate {
            year: Some(caps[3].to_string()),
            month: Some(caps[2].to_string()),
            day: Some(caps[1].to_string()),
        });
    }
    if let Some(caps) = re_ymd().captures(&q) {
        results.push(ParsedDate {
            year: Some(caps[1].to_string()),
            month: Some(caps[2].to_string()),
            day: Some(caps[3].to_string()),
        });
    }
    if let Some(caps) = re_compact().captures(&q) {
        results.push(ParsedDate {
            year: Some(format!("20{}", &caps[3])),
            month: Some(caps[2].to_string()),
            day: Some(caps[1].to_string()),
        });
    }
    if let Some(caps) = re_day_only().captures(&q) {
        if let Ok(d_num) = caps[1].parse::<u32>() {
            if (1..=31).contains(&d_num) {
                results.push(ParsedDate {
                    day: Some(format!("{:02}", d_num)),
                    ..Default::default()
                });
            }
        }
    }

    results
}

pub fn build_date_sql(pd: &ParsedDate, table_alias: &str) -> (Option<String>, Vec<String>) {
    let mut conds = Vec::new();
    let mut params = Vec::new();
    if let Some(ref y) = pd.year {
        conds.push(format!("strftime('%Y', {}.date_taken) = ?", table_alias));
        params.push(y.clone());
    }
    if let Some(ref m) = pd.month {
        conds.push(format!("strftime('%m', {}.date_taken) = ?", table_alias));
        params.push(m.clone());
    }
    if let Some(ref d) = pd.day {
        conds.push(format!("strftime('%d', {}.date_taken) = ?", table_alias));
        params.push(d.clone());
    }
    if conds.is_empty() {
        (None, params)
    } else {
        (Some(conds.join(" AND ")), params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_smart_date_parsing() {
        let y = parse_smart_dates("2024");
        assert_eq!(y.len(), 1);
        assert_eq!(y[0].year.as_deref(), Some("2024"));

        let my = parse_smart_dates("July 2024");
        assert_eq!(my.len(), 1);
        assert_eq!(my[0].year.as_deref(), Some("2024"));
        assert_eq!(my[0].month.as_deref(), Some("07"));

        let md = parse_smart_dates("15th Aug");
        assert_eq!(md.len(), 1);
        assert_eq!(md[0].month.as_deref(), Some("08"));
        assert_eq!(md[0].day.as_deref(), Some("15"));
    }
}
