// SPDX-License-Identifier: MIT

//! Reported inference from a split-sample variance estimate, with explicit withholding.
//!
//! A component receives a normal interval theta +- z SE; the many-restriction statistic of KSS
//! Remark 6 receives z = theta / SE and the upper-tail p-value 1 - Phi(z). Results are withheld
//! with a reason when the variance estimate is nonpositive or when the numerical error of the
//! randomized bulk could change the decision. Weak-identification (q = 1) intervals are not
//! implemented on this route and are reported as such rather than silently replaced.

use super::estimator::SplitResult;

/// Why a standard error, interval or p-value is not reported.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Withheld {
    /// The split variance estimate is zero or negative.
    NonpositiveVariance,
    /// The numerical MCSE of the variance band straddles the decision boundary.
    NumericallyUnresolved,
}

#[derive(Clone, Debug)]
pub struct RestrictionTest {
    pub statistic: f64,
    pub rank: usize,
    pub se: Option<f64>,
    pub z: Option<f64>,
    pub p_upper: Option<f64>,
    pub withheld: Option<Withheld>,
    /// Leading squared-eigenvalue share of B (1 / rank for a projection target).
    pub leading_share: f64,
    /// Cancellation diagnostic: absolute signed terms over |V|.
    pub cancellation: f64,
    /// Variance band from +-2 numerical MCSE of the bulk term.
    pub variance_band: (f64, f64),
}

#[derive(Clone, Debug)]
pub struct ComponentInterval {
    pub estimate: f64,
    pub se: Option<f64>,
    pub lower: Option<f64>,
    pub upper: Option<f64>,
    pub withheld: Option<Withheld>,
    /// Relative numerical MCSE of the SE from the randomized bulk (delta method).
    pub se_relative_mcse: f64,
}

/// Complementary error function (Numerical Recipes erfcc; fractional error below 1.2e-7).
pub fn erfc(x: f64) -> f64 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.5 * z);
    let poly = -z * z - 1.265_512_23
        + t * (1.000_023_68
            + t * (0.374_091_96
                + t * (0.096_784_18
                    + t * (-0.186_288_06
                        + t * (0.278_868_07
                            + t * (-1.135_203_98
                                + t * (1.488_515_87 + t * (-0.822_152_23 + t * 0.170_872_77))))))));
    let r = t * poly.exp();
    if x >= 0.0 {
        r
    } else {
        2.0 - r
    }
}

/// Upper-tail standard normal probability 1 - Phi(z).
pub fn normal_upper(z: f64) -> f64 {
    0.5 * erfc(z / std::f64::consts::SQRT_2)
}

fn band(r: &SplitResult) -> (f64, f64) {
    // V = first - 2 (bulk + ...): the bulk's MCSE enters V with factor two.
    let half = 2.0 * 2.0 * r.bulk_mcse;
    (r.variance - half, r.variance + half)
}

/// Upper-tail test of H0: R beta = 0 at level `alpha` from the restriction kernel's result.
pub fn restriction_test(r: &SplitResult, rank: usize, alpha: f64) -> RestrictionTest {
    let (lo, hi) = band(r);
    let mut out = RestrictionTest {
        statistic: r.theta,
        rank,
        se: None,
        z: None,
        p_upper: None,
        withheld: None,
        leading_share: 1.0 / rank as f64,
        cancellation: r.cancellation(),
        variance_band: (lo, hi),
    };
    if r.variance <= 0.0 || !r.variance.is_finite() {
        out.withheld = Some(Withheld::NonpositiveVariance);
        return out;
    }
    let crit = critical_upper(alpha);
    let z = r.theta / r.variance.sqrt();
    // Decision stability across the numerical band of V (only for a randomized bulk).
    if r.bulk_mcse > 0.0 {
        let z_at = |v: f64| {
            if v > 0.0 {
                r.theta / v.sqrt()
            } else {
                f64::INFINITY * r.theta.signum()
            }
        };
        let (za, zb) = (z_at(lo), z_at(hi));
        if (za > crit) != (zb > crit) {
            out.withheld = Some(Withheld::NumericallyUnresolved);
            out.z = Some(z);
            out.se = Some(r.variance.sqrt());
            return out;
        }
    }
    out.se = Some(r.variance.sqrt());
    out.z = Some(z);
    out.p_upper = Some(normal_upper(z));
    out
}

/// Normal interval for a component at level 1 - alpha.
pub fn component_interval(r: &SplitResult, alpha: f64) -> ComponentInterval {
    let mut out = ComponentInterval {
        estimate: r.theta,
        se: None,
        lower: None,
        upper: None,
        withheld: None,
        se_relative_mcse: if r.variance > 0.0 {
            r.bulk_mcse / r.variance
        } else {
            f64::NAN
        },
    };
    if r.variance <= 0.0 || !r.variance.is_finite() {
        out.withheld = Some(Withheld::NonpositiveVariance);
        return out;
    }
    let se = r.variance.sqrt();
    let c = critical_upper(alpha / 2.0);
    out.se = Some(se);
    out.lower = Some(r.theta - c * se);
    out.upper = Some(r.theta + c * se);
    out
}

/// Upper critical value c with 1 - Phi(c) = p, by bisection on the tail function.
pub fn critical_upper(p: f64) -> f64 {
    let (mut lo, mut hi) = (-10.0_f64, 10.0_f64);
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if normal_upper(mid) > p {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Pseudo-inverse and numerical rank of a small symmetric matrix by cyclic Jacobi rotations.
pub fn symmetric_pinv(a: &[f64], r: usize, rtol: f64) -> (Vec<f64>, usize) {
    let mut m = a.to_vec();
    let mut v = vec![0.0; r * r];
    for i in 0..r {
        v[i * r + i] = 1.0;
    }
    for _sweep in 0..100 {
        let off: f64 = (0..r)
            .flat_map(|i| (0..r).filter(move |&j| j != i).map(move |j| (i, j)))
            .map(|(i, j)| m[i * r + j] * m[i * r + j])
            .sum();
        if off < 1e-30 * (1.0 + (0..r).map(|i| m[i * r + i] * m[i * r + i]).sum::<f64>()) {
            break;
        }
        for p in 0..r {
            for q in p + 1..r {
                let apq = m[p * r + q];
                if apq.abs() < 1e-300 {
                    continue;
                }
                let theta = (m[q * r + q] - m[p * r + p]) / (2.0 * apq);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..r {
                    let (mkp, mkq) = (m[k * r + p], m[k * r + q]);
                    m[k * r + p] = c * mkp - s * mkq;
                    m[k * r + q] = s * mkp + c * mkq;
                }
                for k in 0..r {
                    let (mpk, mqk) = (m[p * r + k], m[q * r + k]);
                    m[p * r + k] = c * mpk - s * mqk;
                    m[q * r + k] = s * mpk + c * mqk;
                }
                for k in 0..r {
                    let (vkp, vkq) = (v[k * r + p], v[k * r + q]);
                    v[k * r + p] = c * vkp - s * vkq;
                    v[k * r + q] = s * vkp + c * vkq;
                }
            }
        }
    }
    let eig: Vec<f64> = (0..r).map(|i| m[i * r + i]).collect();
    let top = eig.iter().copied().fold(0.0_f64, f64::max);
    let keep: Vec<bool> = eig.iter().map(|&e| e > rtol * top.max(1e-300)).collect();
    let rank = keep.iter().filter(|&&k| k).count();
    let mut pinv = vec![0.0; r * r];
    for k in 0..r {
        if !keep[k] {
            continue;
        }
        for i in 0..r {
            for j in 0..r {
                pinv[i * r + j] += v[i * r + k] * v[j * r + k] / eig[k];
            }
        }
    }
    (pinv, rank)
}
