// SPDX-License-Identifier: MIT

//! Sensitivity diagnostics for the units that cannot be predicted from two disjoint sets of others.
//!
//! The pass bounds what it cannot estimate, and the point estimates of the worker variance and of
//! the sum take the noise of a stayer's match mean from the differences between its records. The
//! diagnostics put averages over the movers' units with two predictions in these places, as if the
//! other units were like them. They are no bounds, can be off in either direction and enter nothing
//! else. The dense reference is `fevc/tools/split_inference/stayer_sensitivity.py`, whose notation
//! this file has.
//!
//! A donor is a unit with two predictions, or the contrast of a two-match worker with two. Its product
//! of two residuals R_1 R_2 is unbiased for the error variance of the match mean, or for the sum of
//! those of the two. With the centred sum of squares SS of the records it gives the variance of one
//! record, E[R_1 R_2 + SS / n], whatever the dependence of the records of a match.

use std::collections::BTreeMap;

use super::*;

/// The fewest donors that an average is taken over.
pub const LEAST_DONORS: usize = 30;

/// Whether a number is there, or why not.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u32)]
pub enum SensitivityStatus {
    #[default]
    Given = 0,
    /// Fewer than `LEAST_DONORS` donors.
    FewDonors = 1,
    /// An average of the donors that it needs is not positive.
    NotPositive = 2,
    /// The variance is not positive, and its first term is not either.
    NoFirstTerm = 3,
    /// No stayer has donors with as many records as its own match: a range alone.
    RangeOnly = 4,
    /// There is no stayer to correct for.
    NoStayers = 5,
    /// The stayers' part of the kernel beside controls is not at hand.
    NoKernel = 6,
}

/// The variance of one component with donor averages in its first term.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImputedVariance {
    /// Zero without the status `Given`.
    pub variance: f64,
    /// It was not positive, and its first term stands for it.
    pub replaced: bool,
    pub status: SensitivityStatus,
}

/// A point estimate with donor averages for the noise of the stayers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImputedPoint {
    /// Zero without the status `Given`.
    pub estimate: f64,
    /// From the version by length: its values when the records of a stayer beyond the length of its
    /// donors add nothing to the precision of the match mean, and when they add as much as
    /// independent ones. Both are the estimate for the version by record, and zero where the status is
    /// neither `Given` nor `RangeOnly`.
    pub range: [f64; 2],
    pub status: SensitivityStatus,
}

/// The donors and the stayers with one number of records.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LengthDonors {
    pub records: u64,
    pub donors: u64,
    /// The stayers of this length, and the length of the donors that stand for them: its own, the nearest
    /// shorter one with enough donors, or zero for the variance of one record from all donors.
    pub stayers: u64,
    pub source: u64,
    /// The error variance of a match mean that they are given; zero without stayers of this
    /// length, but for one record.
    pub variance: f64,
}

impl LengthDonors {
    /// No stayer is given an average that is not positive.
    fn usable(&self) -> bool {
        self.stayers == 0 || self.variance > 0.0
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sensitivity {
    pub variance: [ImputedVariance; TARGETS],
    /// The worker variance and the sum: with the variance of the match mean from donors of the same
    /// length, and with the variance of one record from all donors.
    pub by_length: [ImputedPoint; 2],
    pub by_record: [ImputedPoint; 2],
    /// Donors, their average scaled product, and their average variance of one record.
    pub donors: u64,
    pub unit_variance: f64,
    pub record_variance: f64,
    /// Units and contrasts of movers with one prediction whose square is replaced, the stayers, and the
    /// stayers without donors of their own length.
    pub singles: u64,
    pub stayers: u64,
    pub extrapolated: u64,
    /// By number of records, in order.
    pub lengths: Vec<LengthDonors>,
}

/// What the diagnostics need beside the inputs of the report.
#[derive(Clone, Copy, Debug)]
pub struct SensitivityInput<'a> {
    /// The point estimates of the worker variance and of the sum.
    pub point: [f64; 2],
    /// By mover unit, the centred sum of squares of its records' outcomes net of the controls.
    pub within: &'a [f64],
    /// By stayer for the worker variance and the sum, with C_gg the kernel of the estimate and e the
    /// deviations of the outcomes from their mean: sum_r (C_gg 1)_r e_r^2 - e'C_gg e.
    pub forms: StayerForms<'a>,
    pub least: usize,
}

#[derive(Clone, Copy, Debug)]
pub enum StayerForms<'a> {
    /// Without controls it is (n / N)(1 - n / N) times the variance of the stayer's records.
    TwoWay,
    Given([&'a [f64]; 2]),
    Missing,
}

/// The targets with a correction for the stayers.
pub const CORRECTED: [usize; 2] = [0, 3];

/// The averages of the donors, over all choices of the prediction sets.
struct Averages {
    unit: f64,
    record: f64,
    donors: u64,
    /// By length the number of donors and the sum of their products over the length.
    length: BTreeMap<u64, (u64, f64)>,
    /// The least number of donors for an average. Like the numbers above it counts a donor once for every
    /// choice.
    least: u64,
    choices: u64,
}

impl Averages {
    /// From the sums of the choices.
    fn pooled(sums: impl Iterator<Item = Self>) -> Option<Self> {
        let mut out = sums.reduce(|mut sum, own| {
            sum.unit += own.unit;
            sum.record += own.record;
            sum.donors += own.donors;
            for (records, (count, product)) in own.length {
                let (total, products) = sum.length.entry(records).or_default();
                *total += count;
                *products += product;
            }
            sum.least += own.least;
            sum.choices += own.choices;
            sum
        })?;
        let count = f64::max(out.donors as f64, 1.0);
        out.unit /= count;
        out.record /= count;
        Some(out)
    }

    /// The number of donors for one choice, the mean where the choices differ in their flagged units.
    fn of_one(&self, donors: u64) -> u64 {
        (donors + self.choices / 2) / self.choices
    }

    /// The error variance of the mean of `records` records and the length it is taken from.
    fn mean(&self, records: u64) -> (f64, u64) {
        let near = self.length.range(1..=records).rev();
        near.map(|(&n, &(count, sum))| (n, count, sum))
            .find(|&(_, count, _)| count >= self.least)
            .map_or((self.record, 0), |(n, count, sum)| (sum / count as f64, n))
    }
}

impl SplitPanel {
    /// The diagnostics for the inputs and the report of `report`.
    pub fn sensitivity(
        &self,
        input: PanelOutcome<'_>,
        report: &PanelReport,
        more: SensitivityInput<'_>,
    ) -> Result<Sensitivity> {
        within(&self.pool, || {
            self.check_lengths(&input)?;
            let forms = match more.forms {
                StayerForms::Given(x) => x.iter().any(|x| x.len() != self.stayers.len()),
                _ => false,
            };
            if input.leading.is_some() || more.within.len() != self.movers || forms {
                return Err(BackendError::invalid(
                    "split_panel",
                    "the inputs of the sensitivity diagnostics disagree",
                ));
            }
            // With several choices of the prediction sets the averages run over the donors of all of them, and
            // what is imputed is decided once.
            let choices: Vec<(PanelOutcome<'_>, Products)> = self
                .each()
                .map(|panel| {
                    let input = panel.own_input(input);
                    (input, panel.products(&input))
                })
                .collect();
            let evaluations: Vec<Evaluation<'_>> = self
                .each()
                .zip(&choices)
                .map(|(panel, (input, products))| panel.evaluation(*input, products))
                .collect();
            let averages = Averages::pooled(evaluations.iter().map(|x| x.averages(&more)))
                .expect("a panel has a choice of prediction sets");
            let evaluation = &evaluations[0];
            let mut out = Sensitivity {
                donors: averages.of_one(averages.donors),
                unit_variance: averages.unit,
                record_variance: averages.record,
                stayers: self.stayers.len() as u64,
                ..Sensitivity::default()
            };
            let enough = averages.donors >= averages.least;
            self.count_lengths(&averages, enough, &mut out);
            let mut singles = [[0.0; TARGETS]; 2];
            for own in evaluations.iter().map(|x| x.imputed_singles(&averages)) {
                singles = [add(singles[0], own[0]), add(singles[1], own[1])];
            }
            let singles = singles.map(|x| x.map(|x| x / evaluations.len() as f64));
            evaluation.imputed_variances(report, (&averages, singles), enough, &mut out);
            evaluation.imputed_points(&more, &averages, enough, &mut out);
            let numbers = out.variance.iter().map(|x| x.variance);
            let points = out.by_length.iter().chain(&out.by_record);
            let points = points.flat_map(|x| [x.estimate, x.range[0], x.range[1]]);
            if numbers.chain(points).any(|x| !x.is_finite()) {
                return Err(BackendError::invalid(
                    "split_panel",
                    "nonfinite sensitivity diagnostic",
                ));
            }
            Ok(out)
        })
    }

    fn count_lengths(&self, averages: &Averages, enough: bool, out: &mut Sensitivity) {
        let mut lengths: BTreeMap<u64, LengthDonors> = averages
            .length
            .iter()
            .map(|(&records, &(donors, _))| {
                let one = LengthDonors {
                    records,
                    donors: averages.of_one(donors),
                    ..LengthDonors::default()
                };
                (records, one)
            })
            .collect();
        for &(first, end) in &self.stayers {
            let records = u64::from(end - first);
            let one = lengths.entry(records).or_default();
            (one.records, one.stayers) = (records, one.stayers + 1);
            // The variance of one record serves the stayers of every length.
            lengths.entry(1).or_default().records = 1;
        }
        out.lengths = lengths.into_values().collect();
        for one in out.lengths.iter_mut().filter(|_| enough) {
            if one.stayers > 0 || one.records == 1 {
                (one.variance, one.source) = averages.mean(one.records);
            }
        }
        out.extrapolated = out
            .lengths
            .iter()
            .filter(|x| x.source != x.records)
            .map(|x| x.stayers)
            .sum();
    }
}

impl Evaluation<'_> {
    /// The sums of the donors of this choice for `Averages::pooled`. Flagged units give no products, here
    /// as in the pair term.
    fn averages(&self, more: &SensitivityInput<'_>) -> Averages {
        let (panel, sup) = (self.panel, self.panel.supports());
        let mut out = Averages {
            unit: 0.0,
            record: 0.0,
            donors: 0,
            length: BTreeMap::new(),
            least: more.least as u64,
            choices: 1,
        };
        for e in (0..panel.network.edges()).filter(|&e| !sup.one(e) && !self.dropped_edge(e)) {
            let units = self.units(e);
            let mass = |u: u32| panel.mass[u as usize];
            let square = |u: u32| more.within[u as usize] / mass(u);
            let product = self.products.residual[0][e] * self.products.residual[1][e];
            let (scale, record, records) = match *units {
                [a, b] => (
                    panel.contrast_scale(e),
                    0.5 * (product + square(a) + square(b)),
                    (mass(a) == mass(b)).then(|| mass(a)),
                ),
                _ => (
                    mass(units[0]),
                    product + square(units[0]),
                    Some(mass(units[0])),
                ),
            };
            out.unit += scale * product;
            out.record += record;
            out.donors += 1;
            if let Some(records) = records {
                let (count, sum) = out.length.entry(records as u64).or_default();
                *count += 1;
                *sum += scale * product / records;
            }
        }
        out
    }

    /// What the donors' average changes in the first term in place of the squares of the movers' units with
    /// one prediction, and the number of these units and contrasts, the same for every target.
    fn imputed_singles(&self, averages: &Averages) -> [Each; 2] {
        let (panel, sup) = (self.panel, self.panel.supports());
        sum_each(0..panel.network.edges(), |e| {
            if !sup.one(e) || self.dropped_edge(e) {
                return [[0.0; TARGETS]; 2];
            }
            let alone = self.products.alone[e];
            // Of each unit the square with the donors' average, and with its own residual.
            let [new, sum, largest] = self.units(e).iter().fold([[0.0; TARGETS]; 3], |x, &u| {
                let square = self.load(u as usize).map(|g| 4.0 * g * g);
                let own = square.map(|s| s * panel.mass[u as usize] * alone * alone);
                [
                    add(x[0], square.map(|s| s * averages.unit)),
                    add(x[1], own),
                    core::array::from_fn(|t| x[2][t].max(own[t])),
                ]
            });
            let old = core::array::from_fn(|t| if self.level[t] { sum[t] } else { largest[t] });
            [subtract(new, old), [1.0; TARGETS]]
        })
    }

    /// The reported variances with their first term under the contrast rule for two matches, in which an
    /// average of the donors takes the place of the square of a mover's unit with one prediction and of
    /// all that a stayer adds.
    fn imputed_variances(
        &self,
        report: &PanelReport,
        (averages, [change, count]): (&Averages, [Each; 2]),
        enough: bool,
        out: &mut Sensitivity,
    ) {
        let panel = self.panel;
        out.singles = count[0].round() as u64;
        let y = self.input.outcome;
        let (one, _) = averages.mean(1);
        let [stayers] = sum_each(0..panel.stayers.len(), |k| {
            let group = panel.stayer(k);
            let kernel = StayerKernel::new(&self.input, &self.worker, group);
            // As in `Evaluation::stayer`, without what a projected ratio leaves on the diagonal.
            let load = |u: u32| -> Each {
                let own = kernel.diagonal(u).map(|c| c * y[u as usize]);
                subtract(self.load(u as usize), own)
            };
            let n = group.len() as f64;
            let total = group.iter().fold([0.0; TARGETS], |x, &u| add(x, load(u)));
            let spread = group.iter().fold([0.0; TARGETS], |x, &u| {
                let g = load(u);
                add(x, core::array::from_fn(|t| (g[t] - total[t] / n).powi(2)))
            });
            let (mean, _) = averages.mean(group.len() as u64);
            [core::array::from_fn(|t| {
                4.0 * total[t] * total[t] * mean + 4.0 * one * spread[t]
            })]
        });
        let needed = out.singles > 0 || out.stayers > 0;
        let positive = (out.singles == 0 || averages.unit > 0.0)
            && (out.stayers == 0 || one > 0.0)
            && out.lengths.iter().all(LengthDonors::usable);
        out.variance = core::array::from_fn(|t| {
            let status = |status| ImputedVariance {
                status,
                ..ImputedVariance::default()
            };
            if needed && !enough {
                return status(SensitivityStatus::FewDonors);
            }
            if needed && !positive {
                return status(SensitivityStatus::NotPositive);
            }
            let first = report.terms[t].movers + change[t] + stayers[t];
            let value = first - report.terms[t].pair;
            // Beside blocks the pair term is the movers' and says nothing of the stayers.
            let floor = self.input.blocks.map_or(0.0, |_| stayers[t]);
            let replaced = value <= floor;
            if replaced && first <= floor {
                return status(SensitivityStatus::NoFirstTerm);
            }
            ImputedVariance {
                variance: if replaced { first } else { value },
                replaced,
                status: SensitivityStatus::Given,
            }
        });
    }

    fn imputed_points(
        &self,
        more: &SensitivityInput<'_>,
        averages: &Averages,
        enough: bool,
        out: &mut Sensitivity,
    ) {
        let panel = self.panel;
        let status = if out.stayers == 0 {
            SensitivityStatus::NoStayers
        } else if matches!(more.forms, StayerForms::Missing) {
            SensitivityStatus::NoKernel
        } else if !enough {
            SensitivityStatus::FewDonors
        } else {
            SensitivityStatus::Given
        };
        if status != SensitivityStatus::Given {
            let none = ImputedPoint {
                status,
                ..ImputedPoint::default()
            };
            (out.by_length, out.by_record) = ([none; 2], [none; 2]);
            return;
        }
        // The stayers' forms, their weights, and the weights times the noise of the match mean: with the
        // donors' variance at its two ends and with what the records themselves add.
        let [form, sums] = sum_each(0..panel.stayers.len(), |k| {
            let group = panel.stayer(k);
            let n = group.len() as f64;
            let share = n / self.input.records;
            let weight = share * (1.0 - share);
            let (_, square) = stayer_moments(group, self.input.outcome);
            let forms = match more.forms {
                StayerForms::Given(x) => x.map(|x| x[k]),
                _ => [weight * square / (n - 1.0); 2],
            };
            let (mean, source) = averages.mean(group.len() as u64);
            let shorter = source.max(1) as f64 / n;
            [
                [forms[0], forms[1], 0.0, 0.0],
                [
                    weight,
                    weight * (mean + square / n),
                    weight * (mean * shorter + square / n),
                    0.0,
                ],
            ]
        });
        let status = if !out.lengths.iter().all(LengthDonors::usable) {
            SensitivityStatus::NotPositive
        } else if out.extrapolated == out.stayers {
            SensitivityStatus::RangeOnly
        } else {
            SensitivityStatus::Given
        };
        for t in 0..2 {
            let total = more.point[t] + form[t];
            let range = [total - sums[1], total - sums[2]];
            out.by_length[t] = ImputedPoint {
                estimate: if status == SensitivityStatus::Given {
                    range[0]
                } else {
                    0.0
                },
                range: if status == SensitivityStatus::NotPositive {
                    [0.0; 2]
                } else {
                    range
                },
                status,
            };
            let estimate = total - averages.record * sums[0];
            out.by_record[t] = if averages.record > 0.0 {
                ImputedPoint {
                    estimate,
                    range: [estimate; 2],
                    status: SensitivityStatus::Given,
                }
            } else {
                ImputedPoint {
                    status: SensitivityStatus::NotPositive,
                    ..ImputedPoint::default()
                }
            };
        }
    }
}
