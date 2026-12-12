use std::str::FromStr;

use serde_with::DeserializeFromStr;

/// Non-negative fixed-point number in units of 10^-[`Decimal::DIGITS`].
#[derive(PartialEq, Eq, PartialOrd, Ord, Copy, Clone, Hash, Debug, Default, DeserializeFromStr)]
pub struct Decimal(u64);

impl Decimal {
    pub const DIGITS: u32 = 4;
    const ONE: u64 = 10u64.pow(Self::DIGITS);

    pub fn from_raw(raw: u64) -> Self {
        Decimal(raw)
    }

    pub fn raw(self) -> u64 {
        self.0
    }
}

#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum ParseDecimalError {
    #[error("invalid decimal syntax")]
    Invalid,
    #[error("more than {} fractional digits", Decimal::DIGITS)]
    TooPrecise,
    #[error("decimal out of range")]
    Overflow,
}

impl FromStr for Decimal {
    type Err = ParseDecimalError;

    /// Grammar: `DIGIT+ ("." DIGIT{1,4})?`. No sign, whitespace, or digit-less
    /// side of the dot (`.`, `.5`, `1.` are rejected).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (int, frac) = match s.split_once('.') {
            Some((_, "")) => return Err(ParseDecimalError::Invalid),
            Some(parts) => parts,
            None => (s, ""),
        };

        if int.is_empty() || int.bytes().chain(frac.bytes()).any(|b| !b.is_ascii_digit()) {
            return Err(ParseDecimalError::Invalid);
        }

        if frac.len() > Self::DIGITS as usize {
            return Err(ParseDecimalError::TooPrecise);
        }

        // Only digits, so we fail only on overflow
        let int: u64 = int.parse().map_err(|_| ParseDecimalError::Overflow)?;
        let frac = (frac.bytes().chain(std::iter::repeat(b'0')))
            .take(Self::DIGITS as usize)
            .fold(0, |acc, b| acc * 10 + u64::from(b - b'0'));

        int.checked_mul(Self::ONE)
            .and_then(|v| v.checked_add(frac))
            .map(Decimal)
            .ok_or(ParseDecimalError::Overflow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<u64, ParseDecimalError> {
        s.parse::<Decimal>().map(Decimal::raw)
    }

    #[test]
    fn accepts() {
        assert_eq!(parse("0"), Ok(0));
        assert_eq!(parse("1"), Ok(10_000));
        assert_eq!(parse("007"), Ok(70_000));
        assert_eq!(parse("1.5"), Ok(15_000));
        assert_eq!(parse("1.05"), Ok(10_500));
        assert_eq!(parse("0.0001"), Ok(1));
        assert_eq!(parse("2.1234"), Ok(21_234));
        assert_eq!(parse("1844674407370955.1615"), Ok(u64::MAX));
    }

    #[test]
    fn rejects() {
        use ParseDecimalError::*;
        for s in [
            "", ".", ".5", "1.", "-1", "+1", " 1", "1 ", "1.2.3", "1,5", "a", "1e3",
        ] {
            assert_eq!(parse(s), Err(Invalid), "{s:?}");
        }
        assert_eq!(parse("1.00001"), Err(TooPrecise));
        assert_eq!(parse("1.50000"), Err(TooPrecise));
        assert_eq!(parse("1844674407370955.1616"), Err(Overflow));
        assert_eq!(parse("1844674407370956"), Err(Overflow));
        assert_eq!(parse("99999999999999999999"), Err(Overflow));
    }

    #[test]
    fn deserializes_from_csv() {
        #[derive(serde::Deserialize)]
        struct Row {
            #[allow(dead_code)]
            tx: u32,
            amount: Option<Decimal>,
        }

        let rows: Result<Vec<Row>, _> =
            csv::Reader::from_reader("tx,amount\n1,1.5\n2,\n3,2\n".as_bytes())
                .deserialize()
                .collect();
        let amounts: Vec<_> = rows.unwrap().into_iter().map(|r| r.amount).collect();
        assert_eq!(
            amounts,
            [Some(Decimal(15_000)), None, Some(Decimal(20_000))]
        );

        let mut bad = csv::Reader::from_reader("tx,amount\n1,1.23456\n".as_bytes());
        assert!(bad.deserialize::<Row>().next().unwrap().is_err());
    }
}
