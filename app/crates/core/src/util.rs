//! Pequenos utilitários sem dependências.

/// Data civil (UTC) "AAAA-MM-DD" a partir de segundos desde 1970.
/// Algoritmo "days from civil" de Howard Hinnant, ao contrário.
pub fn iso_date_from_unix(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datas_conhecidas() {
        assert_eq!(iso_date_from_unix(0), "1970-01-01");
        assert_eq!(iso_date_from_unix(1_700_000_000), "2023-11-14");
        assert_eq!(iso_date_from_unix(951_782_400), "2000-02-29");
        assert_eq!(iso_date_from_unix(-86_400), "1969-12-31");
    }
}
