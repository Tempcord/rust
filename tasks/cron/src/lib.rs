//! Five-field cron expressions, for Tempcord Tasks. A crate of its own, with no dependencies,
//! so the `#[task]` macro checks expressions at compile time with the same code that runs them.

/// A five-field cron expression:
///
/// ```text
/// ┌───────── minute (0-59)
/// │ ┌─────── hour (0-23)
/// │ │ ┌───── day of month (1-31)
/// │ │ │ ┌─── month (1-12)
/// │ │ │ │ ┌─ day of week (0-6, Sunday = 0)
/// * * * * *
/// ```
///
/// Wildcards, lists (`1,15,30`), ranges (`9-17`) and steps (`*/5`, `1-10/2`), plus `@yearly`,
/// `@annually`, `@monthly`, `@weekly`, `@daily`, `@midnight` and `@hourly`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cron {
    expression: String,
    minutes: u64,
    hours: u64,
    days_of_month: u64,
    months: u64,
    days_of_week: u64,
    // Cron reads the two day fields as "either" when both name particular days.
    day_of_month_restricted: bool,
    day_of_week_restricted: bool,
}

impl Cron {
    /// # Errors
    ///
    /// What's wrong with the expression, in words.
    pub fn parse(expression: &str) -> Result<Self, String> {
        let original = expression.trim();
        let expanded = match original.to_ascii_lowercase().as_str() {
            "@yearly" | "@annually" => "0 0 1 1 *",
            "@monthly" => "0 0 1 * *",
            "@weekly" => "0 0 * * 0",
            "@daily" | "@midnight" => "0 0 * * *",
            "@hourly" => "0 * * * *",
            _ => original,
        };

        let fields: Vec<&str> = expanded.split_whitespace().collect();
        let [minute, hour, day_of_month, month, day_of_week] = fields[..] else {
            return Err(format!(
                "`{original}` isn't a cron expression: it needs 5 fields, minute hour day month weekday."
            ));
        };

        let cron = Self {
            expression: original.to_owned(),
            minutes: field(minute, 0, 59, "minute")?,
            hours: field(hour, 0, 23, "hour")?,
            days_of_month: field(day_of_month, 1, 31, "day of month")?,
            months: field(month, 1, 12, "month")?,
            days_of_week: field(day_of_week, 0, 6, "day of week")?,
            day_of_month_restricted: day_of_month != "*",
            day_of_week_restricted: day_of_week != "*",
        };

        // `0 0 31 2 *` would never run. With a weekday as well it still runs on those weekdays.
        if !cron.day_of_week_restricted && !cron.some_day_exists() {
            return Err(format!("`{original}` names a day that none of its months has."));
        }

        Ok(cron)
    }

    pub fn expression(&self) -> &str {
        &self.expression
    }

    /// Whether the expression runs at this minute. `day_of_week` counts from Sunday = 0.
    pub fn matches(&self, minute: u32, hour: u32, day: u32, month: u32, day_of_week: u32) -> bool {
        self.matches_hour(minute, hour) && self.matches_day(day, month, day_of_week)
    }

    pub fn matches_hour(&self, minute: u32, hour: u32) -> bool {
        has(self.minutes, minute) && has(self.hours, hour)
    }

    pub fn matches_day(&self, day: u32, month: u32, day_of_week: u32) -> bool {
        if !has(self.months, month) {
            return false;
        }
        let by_date = has(self.days_of_month, day);
        let by_weekday = has(self.days_of_week, day_of_week);
        if self.day_of_month_restricted && self.day_of_week_restricted {
            by_date || by_weekday
        } else {
            by_date && by_weekday
        }
    }

    fn some_day_exists(&self) -> bool {
        const LONGEST: [u32; 12] = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
        (1..=12).any(|month| {
            has(self.months, month)
                && (1..=LONGEST[month as usize - 1]).any(|day| has(self.days_of_month, day))
        })
    }
}

fn has(set: u64, value: u32) -> bool {
    set & (1 << value) != 0
}

fn field(text: &str, min: u32, max: u32, name: &str) -> Result<u64, String> {
    let mut set = 0;
    for part in text.split(',') {
        for value in part_values(part, min, max, name)? {
            set |= 1 << value;
        }
    }
    Ok(set)
}

fn number(text: &str, min: u32, max: u32, name: &str) -> Result<u32, String> {
    match text.parse::<u32>() {
        Ok(value) if (min..=max).contains(&value) => Ok(value),
        _ => Err(format!("`{text}` isn't a {name}: use {min} to {max}.")),
    }
}

fn part_values(part: &str, min: u32, max: u32, name: &str) -> Result<Vec<u32>, String> {
    if part == "*" {
        return Ok((min..=max).collect());
    }

    if let Some((range, step)) = part.split_once('/') {
        let step: u32 = step
            .parse()
            .ok()
            .filter(|step| *step >= 1)
            .ok_or_else(|| format!("`{part}`: a step must be a whole number of at least 1."))?;
        let values = if range == "*" {
            (min..=max).collect()
        } else if range.contains('-') {
            part_values(range, min, max, name)?
        } else {
            // `5/15` means from 5 to the end, every 15.
            (number(range, min, max, name)?..=max).collect()
        };
        // Counted from where the range starts: 1-10/2 is 1,3,5,7,9.
        let start = values[0];
        return Ok(values.into_iter().filter(|value| (value - start) % step == 0).collect());
    }

    if let Some((from, to)) = part.split_once('-') {
        let (from, to) = (number(from, min, max, name)?, number(to, min, max, name)?);
        if from > to {
            return Err(format!("`{part}`: a range must go from low to high."));
        }
        return Ok((from..=to).collect());
    }

    Ok(vec![number(part, min, max, name)?])
}

#[cfg(test)]
mod tests {
    use super::Cron;

    #[test]
    fn aliases_and_fields() {
        let daily = Cron::parse("@daily").unwrap();
        assert!(daily.matches(0, 0, 15, 6, 3));
        assert!(!daily.matches(1, 0, 15, 6, 3));

        let business = Cron::parse("*/15 9-17 * * 1-5").unwrap();
        assert!(business.matches(45, 17, 3, 3, 5));
        assert!(!business.matches(45, 18, 3, 3, 5));
        assert!(!business.matches(10, 9, 3, 3, 5));
        assert!(!business.matches(0, 9, 3, 3, 0));
    }

    #[test]
    fn a_step_counts_from_the_start_of_its_range() {
        let cron = Cron::parse("1-10/2 * * * *").unwrap();
        let minutes: Vec<u32> = (0..60).filter(|m| cron.matches(*m, 0, 1, 1, 0)).collect();
        assert_eq!(minutes, [1, 3, 5, 7, 9]);
    }

    #[test]
    fn both_day_fields_mean_either() {
        let cron = Cron::parse("0 0 1 * 1").unwrap();
        assert!(cron.matches(0, 0, 1, 5, 4)); // the first, a Thursday
        assert!(cron.matches(0, 0, 9, 5, 1)); // a Monday, the ninth
        assert!(!cron.matches(0, 0, 9, 5, 2));

        // Only one restricted narrows.
        let cron = Cron::parse("0 0 * * 1").unwrap();
        assert!(!cron.matches(0, 0, 1, 5, 4));
    }

    #[test]
    fn bad_expressions_say_what_is_wrong() {
        assert!(Cron::parse("* * *").unwrap_err().contains("5 fields"));
        assert!(Cron::parse("60 * * * *").unwrap_err().contains("minute"));
        assert!(Cron::parse("*/0 * * * *").unwrap_err().contains("step"));
        assert!(Cron::parse("0 0 31 2 *").unwrap_err().contains("none of its months"));
        assert!(Cron::parse("0 0 30 2 1").is_ok());
    }
}
