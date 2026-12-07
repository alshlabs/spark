#[cfg(test)]
mod test;

const MINUTE: &str = "minute";
const HOUR: &str = "hour";
const DAY_OF_MONTH: &str = "day of month";
const MONTH: &str = "month";
const DAY_OF_WEEK: &str = "day of week";

const MONTH_NAMES: &[(&str, u64)] = &[
  ("JAN", 1),
  ("FEB", 2),
  ("MAR", 3),
  ("APR", 4),
  ("MAY", 5),
  ("JUN", 6),
  ("JUL", 7),
  ("AUG", 8),
  ("SEP", 9),
  ("OCT", 10),
  ("NOV", 11),
  ("DEC", 12),
];

const DAY_NAMES: &[(&str, u64)] = &[
  ("SUN", 0),
  ("MON", 1),
  ("TUE", 2),
  ("WED", 3),
  ("THU", 4),
  ("FRI", 5),
  ("SAT", 6),
];

/// A 5-field cron expression, evaluated in UTC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
  minute: u64,
  hour: u64,
  day_of_month: u64,
  month: u64,
  day_of_week: u64,
  day_of_month_restricted: bool,
  day_of_week_restricted: bool,
}

impl Schedule {
  /// Parses `minute hour day-of-month month day-of-week`.
  ///
  /// # Errors
  ///
  /// Returns [`CronError`] when the expression does not have exactly 5 fields or a field is not a
  /// valid value, range, list or step.
  pub fn parse(expression: &str) -> Result<Self, CronError> {
    let fields: Vec<&str> = expression.split_ascii_whitespace().collect();
    let [minute, hour, day_of_month, month, day_of_week] = fields.as_slice() else {
      return Err(CronError::FieldCount(fields.len()));
    };
    let mut day_of_week_bits = parse_field(day_of_week, DAY_OF_WEEK, 0, 7, DAY_NAMES)?;
    if bit(day_of_week_bits, 7) {
      day_of_week_bits |= 1;
    }
    Ok(Self {
      minute: parse_field(minute, MINUTE, 0, 59, &[])?,
      hour: parse_field(hour, HOUR, 0, 23, &[])?,
      day_of_month: parse_field(day_of_month, DAY_OF_MONTH, 1, 31, &[])?,
      month: parse_field(month, MONTH, 1, 12, MONTH_NAMES)?,
      day_of_week: day_of_week_bits,
      day_of_month_restricted: !day_of_month.starts_with('*'),
      day_of_week_restricted: !day_of_week.starts_with('*'),
    })
  }

  /// Whether the UTC minute containing `unix_seconds` matches.
  #[must_use]
  pub fn matches(
    &self,
    unix_seconds: u64,
  ) -> bool {
    let days = unix_seconds / 86_400;
    let Some(weekday) = days.checked_add(4).map(|d| d % 7) else {
      return false;
    };
    let Some(z) = days.checked_add(719_468) else {
      return false;
    };
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };

    let minute = unix_seconds / 60 % 60;
    let hour = unix_seconds / 3600 % 24;
    let day_of_month_ok = bit(self.day_of_month, day);
    let day_of_week_ok = bit(self.day_of_week, weekday);
    let day_ok = if self.day_of_month_restricted && self.day_of_week_restricted {
      day_of_month_ok || day_of_week_ok
    } else {
      day_of_month_ok && day_of_week_ok
    };
    bit(self.minute, minute) && bit(self.hour, hour) && bit(self.month, month) && day_ok
  }
}

/// Why an expression is not a schedule.
#[derive(Debug, thiserror::Error)]
pub enum CronError {
  /// The expression does not have exactly 5 fields.
  #[error("expected 5 fields, found {0}")]
  FieldCount(usize),
  /// A field holds something that is not a valid value, range, list or step.
  #[error("invalid {field} field {value:?}")]
  InvalidField { field: &'static str, value: String },
}

fn parse_field(
  text: &str,
  field: &'static str,
  min: u64,
  max: u64,
  names: &[(&str, u64)],
) -> Result<u64, CronError> {
  let mut bits = 0;
  for item in text.split(',') {
    let (base, step) = match item.split_once('/') {
      Some((base, step)) => {
        let Some(step) = value(step, 1, u64::MAX, &[]) else {
          return Err(invalid(field, text));
        };
        (base, Some(step))
      }
      None => (item, None),
    };
    let (start, end) = if base == "*" {
      (min, max)
    } else if let Some((start, end)) = base.split_once('-') {
      let Some(start) = value(start, min, max, names) else {
        return Err(invalid(field, text));
      };
      let Some(end) = value(end, min, max, names) else {
        return Err(invalid(field, text));
      };
      if start > end {
        return Err(invalid(field, text));
      }
      (start, end)
    } else {
      if step.is_some() {
        return Err(invalid(field, text));
      }
      let Some(value) = value(base, min, max, names) else {
        return Err(invalid(field, text));
      };
      (value, value)
    };
    let step = step.unwrap_or(1);
    let mut current = start;
    loop {
      if let Some(mask) = mask(current) {
        bits |= mask;
      }
      let Some(next) = current.checked_add(step) else {
        break;
      };
      if next > end {
        break;
      }
      current = next;
    }
  }
  Ok(bits)
}

fn value(
  text: &str,
  min: u64,
  max: u64,
  names: &[(&str, u64)],
) -> Option<u64> {
  let number = match text.parse::<u64>() {
    Ok(number) => Some(number),
    Err(_) => names
      .iter()
      .find(|(name, _)| name.eq_ignore_ascii_case(text))
      .map(|(_, value)| *value),
  }?;
  (min..=max).contains(&number).then_some(number)
}

fn invalid(
  field: &'static str,
  value: &str,
) -> CronError {
  CronError::InvalidField {
    field,
    value: value.to_owned(),
  }
}

fn mask(n: u64) -> Option<u64> {
  u32::try_from(n)
    .ok()
    .and_then(|shift| 1u64.checked_shl(shift))
}

fn bit(
  set: u64,
  n: u64,
) -> bool {
  mask(n).is_some_and(|mask| set & mask != 0)
}
