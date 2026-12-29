//! Playlist range input such as `37-`, `-10`, `3-8` or `1,4,7-9` (1-based).

pub fn parse_ranges(input: &str, max: usize) -> Result<Vec<usize>, String> {
    let mut out = Vec::new();
    if input.trim().is_empty() {
        return Err("type a range such as 37- or 1,4,7-9".into());
    }
    for part in input.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let num = |s: &str| s.trim().parse::<usize>().map_err(|_| format!("'{}' is not a number", s.trim().chars().take(20).collect::<String>()));
        let (lo, hi) = match part.split_once('-') {
            None => {
                let n = num(part)?;
                (n, n)
            }
            Some((a, b)) => {
                let lo = if a.trim().is_empty() { 1 } else { num(a)? };
                let hi = if b.trim().is_empty() { max } else { num(b)? };
                (lo, hi)
            }
        };
        if lo == 0 || lo > hi {
            return Err(format!("'{part}' is not a valid range"));
        }
        for n in lo..=hi.min(max) {
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    if out.is_empty() {
        return Err("that range matches nothing".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_ended_range_runs_to_the_last_item() {
        let v = parse_ranges("37-", 75).unwrap();
        assert_eq!((v[0], *v.last().unwrap(), v.len()), (37, 75, 39));
    }

    #[test]
    fn supports_prefix_lists_and_singles() {
        assert_eq!(parse_ranges("-3", 10).unwrap(), vec![1, 2, 3]);
        assert_eq!(parse_ranges("1, 4, 7-9", 10).unwrap(), vec![1, 4, 7, 8, 9]);
        assert_eq!(parse_ranges("9-20", 10).unwrap(), vec![9, 10]);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse_ranges("", 10).is_err());
        assert!(parse_ranges("0-3", 10).is_err());
        assert!(parse_ranges("5-2", 10).is_err());
        assert!(parse_ranges("abc", 10).is_err());
        assert!(parse_ranges("50-", 10).is_err());
    }
}
