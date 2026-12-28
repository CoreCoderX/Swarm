//! Unit newtypes for sizes, rates, progress percentages, and seed ratios.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A quantity of bytes.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Bytes(u64);

impl Bytes {
    /// Zero bytes.
    pub const ZERO: Self = Self(0);

    /// Wraps a byte count.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the byte count.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Adds two byte counts, saturating at [`u64::MAX`].
    #[must_use]
    pub const fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }

    /// Subtracts, saturating at zero.
    #[must_use]
    pub const fn saturating_sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }
}

impl fmt::Display for Bytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

impl From<u64> for Bytes {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl From<Bytes> for u64 {
    fn from(value: Bytes) -> Self {
        value.0
    }
}

/// A transfer rate in bytes per second.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Rate(u64);

impl Rate {
    /// Zero bytes per second.
    pub const ZERO: Self = Self(0);

    /// Wraps a byte-per-second rate.
    #[must_use]
    pub const fn new(bytes_per_second: u64) -> Self {
        Self(bytes_per_second)
    }

    /// Returns the rate in bytes per second.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Adds two rates, saturating at [`u64::MAX`].
    #[must_use]
    pub const fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

impl fmt::Display for Rate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

impl From<u64> for Rate {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl From<Rate> for u64 {
    fn from(value: Rate) -> Self {
        value.0
    }
}

/// Largest percentage supported by [`Percent`] in basis points.
const PERCENT_MAX_BASIS_POINTS: u16 = 10_000;

/// Error returned when a percentage is outside `0.00%..=100.00%`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("percent must be between 0 and {max} basis points")]
pub struct PercentError {
    /// Inclusive upper bound in basis points.
    pub max: u16,
}

/// A bounded percentage in basis points (`0..=10_000`, i.e. `0.00%..=100.00%`).
///
/// Integer basis points avoid floating-point rounding drift in progress
/// reporting and comparisons. Values above 100% are rejected; seed ratios use
/// [`Ratio`] instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct Percent(u16);

impl Percent {
    /// `0.00%`.
    pub const ZERO: Self = Self(0);
    /// `100.00%`.
    pub const MAX: Self = Self(PERCENT_MAX_BASIS_POINTS);

    /// Creates a percentage from basis points, rejecting values over 10,000.
    pub fn from_basis_points(basis_points: u16) -> Result<Self, PercentError> {
        if basis_points > PERCENT_MAX_BASIS_POINTS {
            return Err(PercentError {
                max: PERCENT_MAX_BASIS_POINTS,
            });
        }
        Ok(Self(basis_points))
    }

    /// Returns the value in basis points (hundredths of a percent).
    #[must_use]
    pub const fn basis_points(self) -> u16 {
        self.0
    }

    /// Returns `true` for exactly `100.00%`.
    #[must_use]
    pub const fn is_complete(self) -> bool {
        self.0 == PERCENT_MAX_BASIS_POINTS
    }

    /// Computes `completed / total` as a percentage rounded down.
    ///
    /// A zero total yields [`Percent::ZERO`]; callers that need to distinguish
    /// "empty but finished" should consult their own completion flag.
    #[must_use]
    pub fn from_ratio(completed: u64, total: u64) -> Self {
        if total == 0 {
            return Self::ZERO;
        }
        let basis_points = u128::from(completed)
            .saturating_mul(u128::from(PERCENT_MAX_BASIS_POINTS))
            / u128::from(total);
        let clamped = u16::try_from(basis_points.min(u128::from(PERCENT_MAX_BASIS_POINTS)))
            .unwrap_or(PERCENT_MAX_BASIS_POINTS);
        Self(clamped)
    }
}

impl fmt::Display for Percent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{:02}%", self.0 / 100, self.0 % 100)
    }
}

impl TryFrom<u16> for Percent {
    type Error = PercentError;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        Self::from_basis_points(value)
    }
}

impl From<Percent> for u16 {
    fn from(value: Percent) -> Self {
        value.0
    }
}

/// Largest seed ratio supported by [`Ratio`], in hundredths (`10000.00`).
pub const RATIO_MAX_HUNDREDTHS: u32 = 1_000_000;

/// Error returned when a seed ratio is outside `0.00..=10000.00`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("ratio must be between 0 and {max} hundredths")]
pub struct RatioError {
    /// Inclusive upper bound in hundredths.
    pub max: u32,
}

/// A seeding ratio (uploaded bytes divided by downloaded bytes) stored in
/// hundredths, so `1.50` is `150`.
///
/// Ratios compare with integer arithmetic only:
/// `uploaded / downloaded >= hundredths / 100`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct Ratio(u32);

impl Ratio {
    /// A ratio of `1.00`.
    pub const ONE: Self = Self(100);

    /// Creates a ratio from hundredths, rejecting values above 1,000,000.
    pub fn from_hundredths(hundredths: u32) -> Result<Self, RatioError> {
        if hundredths > RATIO_MAX_HUNDREDTHS {
            return Err(RatioError {
                max: RATIO_MAX_HUNDREDTHS,
            });
        }
        Ok(Self(hundredths))
    }

    /// Returns the ratio in hundredths.
    #[must_use]
    pub const fn hundredths(self) -> u32 {
        self.0
    }

    /// Returns `true` when the ratio goal has been reached.
    ///
    /// A goal is never satisfied while nothing has been downloaded
    /// (`downloaded == 0`): a seed-only torrent has no meaningful ratio.
    #[must_use]
    pub fn is_satisfied_by(self, uploaded: u64, downloaded: u64) -> bool {
        if downloaded == 0 {
            return false;
        }
        u128::from(uploaded).saturating_mul(100)
            >= u128::from(downloaded).saturating_mul(u128::from(self.0))
    }
}

impl fmt::Display for Ratio {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{:02}", self.0 / 100, self.0 % 100)
    }
}

impl TryFrom<u32> for Ratio {
    type Error = RatioError;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        Self::from_hundredths(value)
    }
}

impl From<Ratio> for u32 {
    fn from(value: Ratio) -> Self {
        value.0
    }
}

#[cfg(test)]
mod tests {
    use super::{Bytes, Percent, PercentError, Rate, Ratio, RatioError};

    #[test]
    fn bytes_and_rate_arithmetic_saturates() {
        assert_eq!(
            Bytes::new(u64::MAX).saturating_add(Bytes::new(1)).get(),
            u64::MAX
        );
        assert_eq!(Bytes::new(3).saturating_sub(Bytes::new(9)), Bytes::ZERO);
        assert_eq!(Rate::new(100).saturating_add(Rate::new(50)).get(), 150);
        assert_eq!(Rate::ZERO.get(), 0);
    }

    #[test]
    fn percent_validates_range_and_formats_basis_points() {
        assert!(Percent::from_basis_points(10_001).is_err());
        assert_eq!(
            Percent::from_basis_points(10_001),
            Err(PercentError { max: 10_000 })
        );
        let half = Percent::from_basis_points(5_000).expect("50%");
        assert_eq!(half.to_string(), "50.00%");
        assert_eq!(
            Percent::from_basis_points(1_234)
                .expect("12.34%")
                .to_string(),
            "12.34%"
        );
        assert!(Percent::MAX.is_complete());
        assert!(!half.is_complete());
        assert!(serde_json::from_str::<Percent>("10001").is_err());
        assert_eq!(serde_json::to_string(&half).expect("serialize"), "5000");
    }

    #[test]
    fn percent_from_ratio_rounds_down_and_clamps() {
        assert_eq!(Percent::from_ratio(0, 0), Percent::ZERO);
        assert_eq!(Percent::from_ratio(1, 3).basis_points(), 3_333);
        assert_eq!(Percent::from_ratio(2, 3).basis_points(), 6_666);
        assert_eq!(Percent::from_ratio(10, 5), Percent::MAX);
        assert_eq!(Percent::from_ratio(u64::MAX, u64::MAX), Percent::MAX);
    }

    #[test]
    fn ratio_compares_with_integer_math_only() {
        assert_eq!(
            Ratio::from_hundredths(1_000_001),
            Err(RatioError { max: 1_000_000 })
        );
        let goal = Ratio::from_hundredths(150).expect("1.50");
        assert_eq!(goal.to_string(), "1.50");
        assert!(!goal.is_satisfied_by(1_000, 1_000));
        assert!(goal.is_satisfied_by(1_500, 1_000));
        assert!(goal.is_satisfied_by(3_000, 2_000));
        assert!(!goal.is_satisfied_by(1_499, 1_000));
        assert!(!goal.is_satisfied_by(u64::MAX, 0));
        // Large values must not overflow.
        assert!(Ratio::ONE.is_satisfied_by(u64::MAX, u64::MAX));
    }
}
