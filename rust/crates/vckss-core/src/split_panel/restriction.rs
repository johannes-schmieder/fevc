// SPDX-License-Identifier: MIT

//! KSS's test of many linear restrictions on the firm effects (Remark 6), with their split-sample
//! variance, on a general panel.
//!
//! With P_U and P_R the projections of the unrestricted and the restricted model, Q = P_U - P_R of
//! rank r, M = I - P_U and D_gg = (Q_gg / r) M_gg^{-1} on the deletion units g the statistic is
//!
//!   theta = |Q y|^2 / r - sum_g y_g' D_gg (M y)_g = y'K y,   K = Q / r - (D M + M D') / 2.
//!
//! It has mean zero under the hypothesis, and theta over its standard error is compared with the upper
//! tail of the standard normal distribution. Two hypotheses have a restricted model that is again
//! two-way: the firm effects of groups of workers differ by constants only, and firm effects are
//! equal within classes of firms. The dense reference is
//! `fevc/tools/split_inference/restriction_panel.py`; `fevc/docs/RESTRICTION_TEST.md` says what the
//! test assumes.

mod design;
mod joint;
mod model;
mod sample;
mod variance;

use std::sync::Arc;
use std::time::Instant;

use rayon::prelude::*;

pub use self::design::DesignRatio;
use self::joint::Joint;
use self::model::{sign, Model, Projections, Ratios};
use self::sample::Sample;
pub use self::variance::FirstTerm;
use self::variance::{
    sums, ExactRows, Kernel, LowRank, Outcome, PairTerms, Plan, PlanOptions, Products,
};
use super::choices::ChoiceOptions;
use super::predictions::PredictionOptions;
use super::PanelOptions;
use crate::error::{BackendError, ErrorCode, Result};
use crate::interrupt::NeverInterrupt;
use crate::rng::{CounterRng, ProbeDomain};
use crate::split_inference::SplitPaths;

/// Edges for which the rows of the projections are solved for where the others are projected.
const EXACT_ROWS: usize = 16;
/// The projected trace of Q may differ from the rank by this many of its standard deviations.
const TRACE_LIMIT: f64 = 6.0;
/// A test needs a standard error of this many times the numerical error of the statistic, which then
/// moves z by a thousandth at most.
const ROUNDING_LIMIT: f64 = 1_000.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Hypothesis {
    /// The firm effects of the groups of workers differ by constants only.
    EqualGroups,
    /// Firm effects are equal within the classes of firms.
    EqualWithin,
}

/// One entry per record in every column.
#[derive(Clone, Copy, Debug)]
pub struct TestInput<'a> {
    pub worker: &'a [u32],
    pub firm: &'a [u32],
    /// The group of the worker or the class of the firm.
    pub code: &'a [u32],
    /// Outcomes for the probabilities with which pairs of units are sampled, or none.
    pub outcome: &'a [f64],
    pub controls: &'a [&'a [f64]],
}

#[derive(Clone, Copy, Debug)]
pub struct TestOptions {
    pub hypothesis: Hypothesis,
    /// The rules of KSS's supplement for pairs of units without an unbiased product, in place of
    /// products made for them.
    pub kss_pairs: bool,
    /// Random projections, and draws of signs for the sum over pairs.
    pub probes: usize,
    pub draws: usize,
    pub seed: u64,
    /// Worker threads; zero uses the caller's pool.
    pub threads: usize,
    pub tolerance: f64,
    /// Exact entries where the network has at most this many nodes (firm levels and workers with
    /// three matches or more) and units.
    pub exact: [usize; 2],
    /// Nodes up to which a fit is factored; larger ones are solved iteratively.
    pub direct: usize,
    /// Subtract the mean of the retained records from the outcome. It changes nothing for workers with
    /// two matches; for the others it takes the level of the outcome out of the correction.
    pub center: bool,
    pub predictions: PredictionOptions,
    pub pairs: usize,
    pub listed: [u64; 2],
    /// Number and seed of the choices of the prediction sets over which the variance is averaged; `exact`
    /// is not read, the size of the sample decides.
    pub choices: ChoiceOptions,
}

impl TestOptions {
    pub fn new(hypothesis: Hypothesis) -> Self {
        let panel = PanelOptions::default();
        Self {
            hypothesis,
            kss_pairs: false,
            probes: 200,
            draws: 64,
            seed: panel.seed,
            threads: 0,
            tolerance: 1e-11,
            exact: [2_000, 10_000],
            direct: model::DIRECT,
            center: true,
            predictions: panel.predictions,
            pairs: panel.pairs,
            listed: panel.listed,
            choices: panel.choices,
        }
    }
}

/// Why there is a statistic but no test. The numbers are those that the native call returns.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoTest {
    /// No estimate of the variance is positive.
    NoVariance = 1,
    /// The standard error is not large against the numerical error of the statistic.
    Rounding = 2,
    /// The design ratio is not above its own noise: what the fitted coefficients of the controls take from
    /// the variance estimate is all of it or cannot be told.
    Controls = 3,
}

/// What the test reports.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TestResult {
    pub theta: f64,
    pub rank: usize,
    /// |Q y|^2 and the leave-out correction.
    pub gain: f64,
    pub correction: f64,
    /// The variance of the statistic: the estimate, or what replaced it, over the design ratio where that
    /// is below one, and without this.
    pub variance: f64,
    pub unadjusted: f64,
    /// The largest share of one direction of the controls in one worker, and the design ratio where it is
    /// large.
    pub control_share: f64,
    pub design: Option<DesignRatio>,
    /// 0: the estimate; 1: not positive, replaced by its first term; 2: by the bound. With several choices of
    /// the prediction sets each has its own replacement, and `variance` is the mean of what they report: this is
    /// then the largest code of one, and `replaced_sets` the number of choices whose estimate was replaced.
    pub replaced: u8,
    pub replaced_sets: usize,
    /// First term less pair term, before any replacement. This, its terms and the bound are means over the
    /// choices.
    pub estimate: f64,
    pub first: FirstTerm,
    /// The sum over ordered pairs in its three parts; the pair term is twice their sum.
    pub separable: f64,
    pub dependence: f64,
    pub pair_correction: f64,
    /// The statistic over its standard error; none where the test is withheld.
    pub z: Option<f64>,
    pub withheld: Option<NoTest>,
    /// The size of the numerical error of the statistic from rounding and the solver.
    pub rounding: f64,
    /// Numerical standard error of the variance and its parts: draws of the separable sum,
    /// sampling of pairs, projected entries, and projected ratios in the first term.
    pub variance_error: f64,
    pub error_parts: [f64; 4],
    /// Number and seed of the choices of the prediction sets, and the standard deviation over them of the
    /// variances that they report, on the scale of `variance`: how much one choice moves it, not an error of
    /// the mean.
    pub choices: usize,
    pub choice_seed: u64,
    pub choice_spread: f64,
    /// Numerical standard error of the statistic, from the projected ratios.
    pub theta_error: f64,
    /// The largest entry Q_gg of a unit, and the largest share of one unit in the quadratic part of the
    /// variance, by the sizes of the leave-out products.
    pub largest_gain: f64,
    pub largest_share: f64,
    /// The trace of Q without controls, by projections or exactly, less the rank.
    pub trace_error: f64,
    pub exact: bool,
    /// Units with an exact leave-out ratio where the others are projected: the controls take much of
    /// what the effects leave to them.
    pub exact_ratios: usize,
    /// Units, those that are contrasts of two matches, those with one prediction.
    pub units: [usize; 3],
    pub records: usize,
    pub matches: usize,
    /// Workers with two matches or more, and stayers, who enter with controls only.
    pub workers: [usize; 2],
    /// Firms, those in more than one group's sample, and those in one only.
    pub firms: [usize; 3],
    pub groups: usize,
    /// Pairs of units with a product of their own, of all choices together.
    pub pairs: u64,
    pub solves: u64,
}

/// The sample, the network with its predictions and the geometry of the two fits.
#[derive(Debug)]
pub struct RestrictionTest {
    options: TestOptions,
    sample: Sample,
    model: Model,
    joint: Option<Joint>,
    /// The predictions, and the further choices of them.
    plan: Plan,
    further: Vec<Plan>,
    ratios: Ratios,
    /// Edges with exact ratios among projected ones, because the controls take much of them.
    exact_ratios: usize,
    /// Ratios of the edges in the kernel, what the controls add, and the entry of an edge with itself.
    kernel: (Vec<f64>, Option<LowRank>, Vec<f64>),
    control_share: f64,
    design: Option<DesignRatio>,
    pool: Option<Arc<rayon::ThreadPool>>,
    solves: u64,
    /// Seconds for the sample and the plan, and for the geometry.
    pub seconds: [f64; 2],
}

/// The mean over the choices of the prediction sets.
fn mean(own: impl Iterator<Item = f64>) -> f64 {
    let (sum, count) = own.fold((0.0, 0.0), |(sum, count), x| (sum + x, count + 1.0));
    sum / count
}

/// sum_k c_k a_k.
fn mixed(a: &[&[f64]], c: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; a[0].len()];
    for (a, c) in a.iter().zip(c).filter(|x| *x.1 != 0.0) {
        for (out, a) in out.iter_mut().zip(*a) {
            *out += c * a;
        }
    }
    out
}

fn within<T: Send>(pool: &Option<Arc<rayon::ThreadPool>>, f: impl FnOnce() -> T + Send) -> T {
    match pool {
        Some(pool) => pool.install(f),
        None => f(),
    }
}

impl RestrictionTest {
    pub fn new(input: TestInput<'_>, options: TestOptions) -> Result<Self> {
        Self::with_predictions(input, options, None)
    }

    /// With given choices of the predictions of the units, the edges of the network, for comparisons with
    /// the reference.
    pub fn with_predictions(
        input: TestInput<'_>,
        options: TestOptions,
        paths: Option<Vec<SplitPaths>>,
    ) -> Result<Self> {
        if options.probes < 4 || options.draws < 2 {
            return Err(BackendError::invalid(
                "restriction_test",
                "the test needs at least four projections and two draws",
            ));
        }
        let pool = if options.threads > 0 {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(options.threads)
                .build()
                .map_err(|error| BackendError::invalid("restriction_test", error.to_string()))?;
            Some(Arc::new(pool))
        } else {
            None
        };
        let mut out = within(&pool, || Self::build(input, options, paths))?;
        out.pool = pool;
        Ok(out)
    }

    fn build(
        input: TestInput<'_>,
        options: TestOptions,
        paths: Option<Vec<SplitPaths>>,
    ) -> Result<Self> {
        let start = Instant::now();
        if !input.outcome.is_empty() {
            check_outcome(input.outcome, input.worker.len())?;
        }
        let sample = Sample::new(&input, options.hypothesis, &mut NeverInterrupt)?;
        let model = Model::new(&sample, options.tolerance, options.exact, options.direct)?;
        if model.rank < 1 {
            return Err(BackendError::new(
                ErrorCode::SingularInformation,
                "restriction_test",
                "the hypothesis restricts nothing in this sample",
            ));
        }
        let joint = if input.controls.is_empty() {
            None
        } else {
            Some(Joint::new(&model, &sample, input.controls)?)
        };
        let value = if input.outcome.is_empty() {
            Vec::new()
        } else {
            let y = ordered(&sample, input.outcome, options.center);
            model.edge_values(&joint::unit_sums(&sample, &y))
        };
        let (mut plan, mut further) = plans(&model, paths, &value, &options)?;
        let planned = start.elapsed().as_secs_f64();
        let mut solves = 2 * input.controls.len() as u64;
        let (mut ratios, found) = geometry(&model, &options)?;
        if let Some(found) = found {
            for plan in core::iter::once(&mut plan).chain(&mut further) {
                plan.entries = plan.entries(&found)?;
            }
        }
        let mut exact_ratios = 0;
        if !model.is_exact() {
            if let Some(joint) = &joint {
                exact_ratios = joint.exact_ratios(&model, &mut ratios, options.probes)?;
            }
            solves += 2 * (options.probes + exact_ratios) as u64;
        }
        let kernel = match &joint {
            Some(joint) => {
                let (own, low, itself) = joint.kernel(&model, &ratios.ratio, &ratios.inverse)?;
                (own, Some(low), itself)
            }
            None => (ratios.ratio.clone(), None, vec![0.0; model.edges()]),
        };
        let mut out = Self {
            options,
            sample,
            model,
            joint,
            plan,
            further,
            ratios,
            exact_ratios,
            kernel,
            control_share: 0.0,
            design: None,
            pool: None,
            solves,
            seconds: [planned, 0.0],
        };
        if let Some(joint) = &out.joint {
            let share = joint.largest_share(&out.sample);
            let most = design::most(out.sample.order.len());
            let design = if share > design::SHARE_LIMIT {
                Some(out.design_ratio(joint, design::ENOUGH, most)?)
            } else {
                None
            };
            out.solves += design.map_or(0, |x| x.solves());
            (out.control_share, out.design) = (share, design);
        }
        out.seconds[1] = start.elapsed().as_secs_f64() - planned;
        Ok(out)
    }

    /// Records of the sample.
    pub fn keep(&self) -> &[bool] {
        &self.sample.keep
    }

    pub fn rank(&self) -> usize {
        self.joint.as_ref().map_or(self.model.rank, |x| x.rank)
    }

    /// Bytes on the heap of the plans and the entries.
    pub fn bytes(&self) -> u64 {
        self.plans().map(Plan::bytes).sum()
    }

    /// The choices of the predictions.
    fn plans(&self) -> impl Iterator<Item = &Plan> {
        core::iter::once(&self.plan).chain(&self.further)
    }

    /// The test of an outcome with one value per input record.
    pub fn evaluate(&self, outcome: &[f64]) -> Result<TestResult> {
        check_outcome(outcome, self.sample.keep.len())?;
        within(&self.pool, || self.run(outcome))
    }

    fn run(&self, outcome: &[f64]) -> Result<TestResult> {
        let (model, plan) = (&self.model, &self.plan);
        let rank = self.rank() as f64;
        let y = ordered(&self.sample, outcome, self.options.center);
        let fits = match &self.joint {
            Some(joint) => joint.fits(model, &self.sample, &y)?,
            None => {
                let value = model.edge_values(&joint::unit_sums(&self.sample, &y));
                let [[p, q]] = <[_; 1]>::try_from(model.images(&[value.clone()])?)
                    .expect("one vector was given");
                let residual = value.iter().zip(&p).map(|(z, p)| z - p).collect();
                [residual, q, value]
            }
        };
        let [gain] = sums(fits[1].len(), |k| [fits[1][k] * fits[1][k]]);
        let at = |ratio: &[f64], inverse: &[f64]| self.outcome((ratio, inverse), &y, &fits);
        let (correction, own) = at(&self.ratios.ratio, &self.ratios.inverse)?;
        let products = self.products(&own.value, &self.ratios.inverse);
        let firsts = self.first_terms(&products, &own);
        let first = FirstTerm::mean(&firsts);

        // The same without each group of projections: a jackknife for the noise of the ratios.
        let replicates: Vec<[f64; 2]> = self
            .ratios
            .without
            .par_iter()
            .map(|[ratio, inverse]| {
                let (correction, own) = at(ratio, inverse)?;
                let firsts = self.first_terms(&self.products(&own.value, inverse), &own);
                Ok([correction, FirstTerm::mean(&firsts).total()])
            })
            .collect::<Result<_>>()?;
        let jackknife = |k: usize| {
            let n = replicates.len() as f64;
            let mean = replicates.iter().map(|x| x[k]).sum::<f64>() / n;
            let square: f64 = replicates.iter().map(|x| (x[k] - mean).powi(2)).sum();
            if replicates.is_empty() {
                0.0
            } else {
                ((n - 1.0) / n * square).sqrt()
            }
        };

        let diagonal = self.diagonal();
        // The edges with exact rows are common to all choices: those of the first one's products.
        let a: Vec<&[f64]> = products.iter().map(|x| &x.first[..]).collect();
        let exact = self.exact_rows(a[0], &diagonal[1])?;
        let kernel = self.on_pairs(&exact, &diagonal);
        let separable_sum = self.separable(&kernel, &a)?;
        let products: Vec<_> = products.into_iter().map(|x| vec![x]).collect();
        let pairs = self.pair_terms(&kernel, &products)?;
        let of = |part: fn(&PairTerms) -> f64| mean(pairs.iter().map(|x| part(&x[0])));
        let (dependence, pair_correction) = (of(|x| x.dependence), of(|x| x.correction));
        let Separable {
            mean: separable,
            error: separable_error,
            share,
            ref by_choice,
        } = separable_sum;
        let estimate = first.total() - 2.0 * (separable + dependence + pair_correction);

        // What every choice reports, with its own replacement of an estimate that is not positive, and the
        // mean of these. Averaged before it is replaced, a mean of positive and negative estimates can be small
        // and positive, and the test then rejects.
        let reports: Vec<(f64, u8)> = firsts
            .iter()
            .zip(&pairs)
            .zip(by_choice)
            .map(|((first, x), s)| {
                let estimate = first.total() - 2.0 * (s + x[0].dependence + x[0].correction);
                if estimate > 0.0 {
                    (estimate, 0)
                } else if first.total() > 0.0 {
                    (first.total(), 1)
                } else {
                    (first.bound, 2)
                }
            })
            .collect();
        let unadjusted = mean(reports.iter().map(|x| x.0));
        let replaced = reports.iter().map(|x| x.1).max().unwrap_or(0);
        let kept = reports.iter().filter(|x| x.1 == 0).count();
        let count = reports.len() as f64;
        let choice_spread = {
            let square: f64 = reports.iter().map(|x| (x.0 - unadjusted).powi(2)).sum();
            (square / (count - 1.0).max(1.0)).sqrt()
        };
        // Numerical errors of the pair terms, which the choices with a replaced estimate do not have. Every
        // choice has a sample of pairs of its own; the draws and the projections are common to all.
        let of_kept = |part: fn(&PairTerms) -> f64| -> f64 {
            let pairs = reports.iter().zip(&pairs).filter(|x| x.0 .1 == 0);
            pairs.map(|(_, x)| part(&x[0])).sum()
        };
        let sampling = of_kept(|x| x.sampling).sqrt() / count;
        let entries = of_kept(|x| x.entries.sqrt()) / count;
        let separable_error = separable_error * (kept as f64 / count);
        // Where a control rests on few movers: what the fitted coefficients take from the estimate.
        let divisor = self.design.map_or(Some(1.0), |x| x.divisor());
        let scale = divisor.map_or(1.0, |x| 1.0 / x);
        let variance = scale * unadjusted;
        let pairs = 2.0 * scale;
        let parts = [
            pairs * separable_error,
            pairs * sampling,
            pairs * entries,
            scale * jackknife(1),
        ];
        let theta = gain / rank - correction;
        let largest_gain = match (&self.joint, &self.kernel.1) {
            (Some(joint), Some(low)) => joint.largest_gain(model, low, &diagonal[1]),
            _ => diagonal[1].iter().copied().fold(0.0, f64::max),
        };
        if !(theta.is_finite() && variance.is_finite()) {
            return Err(BackendError::new(
                ErrorCode::NonfiniteCorrectedTarget,
                "restriction_test",
                "the statistic or its variance is not finite",
            ));
        }
        let rounding = self.rounding(outcome, &y, &fits, own.shifted)?;
        let withheld = if variance <= 0.0 {
            Some(NoTest::NoVariance)
        } else if variance.sqrt() < ROUNDING_LIMIT * rounding {
            Some(NoTest::Rounding)
        } else if divisor.is_none() {
            Some(NoTest::Controls)
        } else {
            None
        };
        let exact_solves = 2 * exact.rows.len() as u64;
        let draws = if model.is_exact() {
            0
        } else {
            6 * self.draws() as u64
        };
        Ok(TestResult {
            theta,
            rank: self.rank(),
            gain,
            correction,
            variance,
            unadjusted,
            control_share: self.control_share,
            design: self.design,
            replaced,
            replaced_sets: reports.len() - kept,
            estimate,
            first,
            separable,
            dependence,
            pair_correction,
            z: withheld.is_none().then(|| theta / variance.sqrt()),
            withheld,
            rounding,
            variance_error: parts.iter().map(|x| x * x).sum::<f64>().sqrt(),
            error_parts: parts,
            choices: 1 + self.further.len(),
            choice_seed: self.options.choices.seed,
            choice_spread: scale * choice_spread,
            theta_error: jackknife(0),
            largest_gain,
            largest_share: share,
            trace_error: self.ratios.trace - model.rank as f64,
            exact: model.is_exact(),
            exact_ratios: self.exact_ratios,
            units: [
                plan.edges(),
                model.network.contrasts,
                (0..plan.edges()).filter(|&e| plan.one(e)).count(),
            ],
            records: self.sample.order.len(),
            matches: self.sample.worker.len(),
            workers: [self.sample.workers, self.sample.stayer.len() - 1],
            firms: self.sample.firms,
            groups: self.sample.groups,
            pairs: self
                .plans()
                .map(|x| x.frame_size.sampled_direct + x.frame_size.sampled_shared)
                .sum(),
            solves: self.solves + 3 + replicates.len() as u64 + exact_solves + draws,
        })
    }

    /// The leave-out products of every choice of the predictions.
    fn products(&self, value: &[f64], inverse: &[f64]) -> Vec<Products> {
        self.plans().map(|x| x.products(value, inverse)).collect()
    }

    fn first_terms(&self, products: &[Products], own: &Outcome) -> Vec<FirstTerm> {
        self.plans()
            .zip(products)
            .map(|(plan, x)| plan.first_term(x, own))
            .collect()
    }

    /// The pair terms of every choice for its products of several outcomes.
    fn pair_terms(
        &self,
        kernel: &Kernel<'_>,
        products: &[Vec<Products>],
    ) -> Result<Vec<Vec<PairTerms>>> {
        // The last plan has the steps of all.
        let steps = self.further.last().unwrap_or(&self.plan).steps();
        self.plans()
            .zip(products)
            .map(|(plan, x)| {
                let entries = &plan.entries;
                let kernel = Kernel { entries, ..*kernel };
                plan.pair_terms(&kernel, x, !self.options.kss_pairs, &steps)
            })
            .collect()
    }

    /// Draws of signs for the sum over pairs: at least two for every choice of the predictions.
    fn draws(&self) -> usize {
        self.options.draws.max(2 * (1 + self.further.len()))
    }

    /// The correction of the statistic, with the loads and leave-out residuals of the edges, at these
    /// ratios and leave-out factors of the fits without controls.
    fn outcome(
        &self,
        geometry: (&[f64], &[f64]),
        y: &[f64],
        fits: &[Vec<f64>; 3],
    ) -> Result<(f64, Outcome)> {
        let (ratio, inverse) = geometry;
        if let Some(joint) = &self.joint {
            let blocks = joint.blocks(&self.model, ratio, inverse)?;
            return joint.outcome(&self.model, &self.sample, &blocks, y, fits);
        }
        let [residual, gain, value] = fits;
        let shifted: Vec<f64> = ratio.iter().zip(value).map(|(d, z)| d * z).collect();
        let fitted = self.model.unrestricted(core::slice::from_ref(&shifted))?;
        let [correction] = sums(value.len(), |e| [shifted[e] * residual[e]]);
        // K z = Q z / r - (D M z + M D z) / 2.
        let load = (0..value.len()).map(|e| {
            let maker = ratio[e] * residual[e] + shifted[e] - fitted[0][e];
            gain[e] / self.model.rank as f64 - 0.5 * maker
        });
        Ok((
            correction,
            Outcome {
                value: value.clone(),
                load: load.collect(),
                within: vec![0.0; value.len()],
                left_out: residual.iter().zip(inverse).map(|(e, m)| e * m).collect(),
                stayers: 0.0,
                shifted: joint::norm(&shifted),
            },
        ))
    }

    /// The size of the numerical error of the statistic for this outcome, with `shifted` the size of D'y.
    ///
    /// The correction y'D'M y holds D'y times the residuals M y. The error of the residuals is what a second
    /// fit still finds in them, or the tolerance of the iterative solver, which cannot fit a rounding error,
    /// and the last digit of the outcome as it came, with its level.
    fn rounding(
        &self,
        outcome: &[f64],
        y: &[f64],
        fits: &[Vec<f64>; 3],
        shifted: f64,
    ) -> Result<f64> {
        let [residual, _, value] = fits;
        let raw: f64 = self.sample.order.iter().map(|&i| outcome[i].powi(2)).sum();
        let error = if self.model.is_iterative() {
            self.options.tolerance * joint::norm(if self.joint.is_some() { y } else { value })
        } else if let Some(joint) = &self.joint {
            let [again, _, _] = joint.fits(&self.model, &self.sample, residual)?;
            let found: Vec<f64> = residual.iter().zip(&again).map(|(x, y)| x - y).collect();
            joint::norm(&found)
        } else {
            joint::norm(&self.model.unrestricted(core::slice::from_ref(residual))?[0])
        };
        Ok(shifted * (error + f64::EPSILON * raw.sqrt()))
    }

    /// The kernel on the listed pairs of units of the first choice, with these exact rows.
    fn on_pairs<'a>(&'a self, exact: &'a ExactRows, diagonal: &'a [Vec<f64>; 2]) -> Kernel<'a> {
        Kernel {
            model: &self.model,
            entries: &self.plan.entries,
            exact,
            ratio: &self.kernel.0,
            rank: self.rank() as f64,
            low: self.kernel.1.as_ref(),
            diagonal: [&diagonal[0], &diagonal[1]],
            probes: self.options.probes as f64,
        }
    }

    /// Diagonal entries of P_U and Q without controls.
    fn diagonal(&self) -> [Vec<f64>; 2] {
        let Ratios { ratio, inverse, .. } = &self.ratios;
        let gain = ratio
            .iter()
            .zip(inverse)
            .map(|(d, m)| d * self.model.rank as f64 / m);
        [
            inverse.iter().map(|m| 1.0 - 1.0 / m).collect(),
            gain.collect(),
        ]
    }

    /// Exact rows for the edges whose leave-out products and entries are large: most of the noise of the
    /// projections and of the draws is with them. The choice does not use the noisy entries.
    fn exact_rows(&self, a: &[f64], gain: &[f64]) -> Result<ExactRows> {
        if self.model.is_exact() {
            return Ok(ExactRows::default());
        }
        let size = |e: usize| (a[e] * gain[e]).abs();
        let mut chosen: Vec<usize> = (0..a.len()).collect();
        chosen.sort_unstable_by(|&x, &y| size(y).total_cmp(&size(x)).then(x.cmp(&y)));
        chosen.truncate(EXACT_ROWS);
        let ones: Vec<Vec<f64>> = chosen
            .iter()
            .map(|&e| {
                let mut x = vec![0.0; a.len()];
                x[e] = 1.0;
                x
            })
            .collect();
        let mut place = vec![0; a.len()];
        for (k, &e) in chosen.iter().enumerate() {
            place[e] = k as u32 + 1;
        }
        Ok(ExactRows {
            place,
            rows: self.model.images(&ones)?,
        })
    }

    /// S(a, a) = sum_{e != l} C_el^2 a_e a_l for the products a of every choice of the predictions.
    ///
    /// With v = sqrt(a+) s or sqrt(a-) s for random signs s the mean of sum_e a_e (C v)_e^2 is the part of
    /// the positive or of the negative a_l, the entries of an edge with itself included. These are what
    /// the projected ratios and, with controls, the two matches of a worker leave.
    ///
    /// The draws are dealt to the choices in turn, so that they are no more than for one.
    fn separable(&self, kernel: &Kernel<'_>, products: &[&[f64]]) -> Result<Separable> {
        let (edges, choices) = (products[0].len(), products.len());
        // By edge the mean size of its products.
        let size: Vec<f64> = (0..edges)
            .map(|e| mean(products.iter().map(|a| a[e].abs())))
            .collect();
        let largest = |row: &[f64]| {
            let total: f64 = row.iter().zip(&size).map(|(x, a)| x * a).sum();
            let most = row
                .iter()
                .zip(&size)
                .map(|(x, a)| x * a)
                .fold(0.0, f64::max);
            if total > 0.0 {
                2.0 * most / total
            } else {
                0.0
            }
        };
        if self.model.is_exact() {
            let rows: Vec<(Vec<f64>, f64)> = (0..edges)
                .into_par_iter()
                .map(|e| {
                    let (mut sum, mut row) = (vec![0.0; choices], 0.0);
                    for l in (0..edges).filter(|&l| l != e) {
                        let c = kernel.exact_entry(e, l).unwrap_or(f64::NAN);
                        for (sum, a) in sum.iter_mut().zip(products) {
                            *sum += c * c * a[l];
                        }
                        row += c * c * size[l];
                    }
                    (sum, row)
                })
                .collect();
            let of = |(k, a): (usize, &&[f64])| rows.iter().zip(*a).map(|(x, a)| x.0[k] * a).sum();
            let by_choice: Vec<f64> = products.iter().enumerate().map(of).collect();
            let row: Vec<f64> = rows.iter().map(|x| x.1).collect();
            return Ok(Separable {
                mean: mean(by_choice.iter().copied()),
                by_choice,
                error: 0.0,
                share: largest(&row),
            });
        }
        // The edges with exact rows: their pairs in full. The others: by draws.
        let place = &kernel.exact.place;
        let mut totals = vec![0.0; choices];
        let mut row = vec![0.0; edges];
        for e in (0..edges).filter(|&e| place[e] > 0) {
            for l in (0..edges).filter(|&l| l != e) {
                let c = kernel.exact_entry(e, l).unwrap_or(f64::NAN);
                for (total, a) in totals.iter_mut().zip(products) {
                    *total += c * c * a[e] * a[l] * if place[l] > 0 { 1.0 } else { 2.0 };
                }
                row[e] += c * c * size[l];
                if place[l] == 0 {
                    row[l] += c * c * size[e];
                }
            }
        }
        let rests: Vec<Vec<f64>> = products
            .iter()
            .map(|a| {
                let of = |(e, &a): (usize, &f64)| if place[e] > 0 { 0.0 } else { a };
                a.iter().enumerate().map(of).collect()
            })
            .collect();
        let rest: Vec<&[f64]> = rests.iter().map(Vec::as_slice).collect();
        let rng = CounterRng::new(self.options.seed ^ 0x5245_5354_5249_4354);
        let draws: Vec<(Vec<f64>, Vec<f64>)> = (0..self.draws())
            .into_par_iter()
            .map(|k| self.signed(kernel, &rest, rest[k % choices], rng, k))
            .collect::<Result<_>>()?;
        for (_, square) in &draws {
            for (e, x) in square.iter().enumerate().filter(|x| place[x.0] == 0) {
                row[e] += x / draws.len() as f64;
            }
        }
        // The mean and its variance from the draws of every choice.
        let (mut drawn, mut variance) = (0.0, 0.0);
        for k in 0..choices {
            let own = || draws.iter().skip(k).step_by(choices).map(|x| x.0[k]);
            let n = own().count() as f64;
            let center = mean(own());
            let spread: f64 = own().map(|x| (x - center).powi(2)).sum();
            drawn += center;
            variance += spread / (n * (n - 1.0));
        }
        let count = choices as f64;
        let itself: Vec<f64> = rest.iter().map(|a| self.itself(a)).collect();
        let total = mean(totals.iter().copied()) + drawn / count - mean(itself.iter().copied());
        // By choice, from all draws: S(a_k, a_k) is 2 S(a_k, b) - S(b, b) but for the square of a_k - b, with b
        // the mean of the products in the draws. The sums are shifted together so that their mean is `total`,
        // which is unbiased, and replacing an estimate only raises the variance. A choice's own few draws would
        // have no part missing, but more noise.
        let against: Vec<f64> = (0..choices)
            .map(|k| totals[k] + 2.0 * mean(draws.iter().map(|x| x.0[k])) - itself[k])
            .collect();
        let center = mean(against.iter().copied());
        Ok(Separable {
            mean: total,
            by_choice: against.iter().map(|x| total + (x - center)).collect(),
            error: variance.sqrt() / count,
            share: largest(&row),
        })
    }

    /// Draw `k` of sum_{e, l} C_el^2 w_e a_l for every w of `weights`, with six solves, and by edge that of
    /// sum_l C_el^2 |a_l|.
    fn signed(
        &self,
        kernel: &Kernel<'_>,
        weights: &[&[f64]],
        a: &[f64],
        rng: CounterRng,
        k: usize,
    ) -> Result<(Vec<f64>, Vec<f64>)> {
        let [plus, minus] = [1.0, -1.0].map(|side| -> Vec<f64> {
            (0..a.len())
                .map(|e| {
                    let s = sign(rng, ProbeDomain::ComponentInference, k, e);
                    s * (side * a[e]).max(0.0).sqrt()
                })
                .collect()
        });
        let [plus, minus] = [self.apply(kernel, &plus)?, self.apply(kernel, &minus)?];
        let values = weights.iter().map(|w| {
            sums(a.len(), |e| {
                [w[e] * (plus[e] * plus[e] - minus[e] * minus[e])]
            })[0]
        });
        let square = plus.iter().zip(&minus).map(|(x, y)| x * x + y * y);
        Ok((values.collect(), square.collect()))
    }

    /// The part of an edge with itself in these draws, whose entry is known with controls, and the error of
    /// the projected ratio.
    fn itself(&self, a: &[f64]) -> f64 {
        let maker = |e: usize| 1.0 / self.ratios.inverse[e];
        let [own] = sums(a.len(), |e| {
            let error = self.ratios.variance[e] * maker(e) * maker(e);
            [(self.kernel.2[e].powi(2) + error) * a[e] * a[e]]
        });
        own
    }

    /// C v: three solves.
    fn apply(&self, kernel: &Kernel<'_>, v: &[f64]) -> Result<Vec<f64>> {
        let scaled: Vec<f64> = v.iter().zip(kernel.ratio).map(|(v, d)| v * d).collect();
        let [p, q] = <[_; 1]>::try_from(self.model.images(&[v.to_vec()])?)
            .map(|[x]| x)
            .expect("one vector was given");
        let shifted = &self.model.unrestricted(core::slice::from_ref(&scaled))?[0];
        let mut out: Vec<f64> = (0..v.len())
            .map(|e| q[e] / kernel.rank + 0.5 * (kernel.ratio[e] * p[e] + shifted[e]) - scaled[e])
            .collect();
        if let Some(low) = kernel.low {
            let project = |x: &[f64], width: usize| -> Vec<f64> {
                let mut sum = vec![0.0; width];
                if width > 0 {
                    for (row, v) in x.chunks(width).zip(v) {
                        for (sum, x) in sum.iter_mut().zip(row) {
                            *sum += x * v;
                        }
                    }
                }
                sum
            };
            let [n, m] = low.widths;
            let (z, w, b) = (
                project(&low.free, n),
                project(&low.tied, m),
                project(&low.shift, n),
            );
            let dot = |x: &[f64], e: usize, y: &[f64]| -> f64 {
                let row = &x[e * y.len()..(e + 1) * y.len()];
                row.iter().zip(y).map(|(x, y)| x * y).sum()
            };
            for (e, out) in out.iter_mut().enumerate() {
                *out += (dot(&low.free, e, &z) - dot(&low.tied, e, &w)) / kernel.rank
                    + 0.5 * (dot(&low.shift, e, &z) + dot(&low.free, e, &b));
            }
        }
        Ok(out)
    }
}

/// The separable part of the sum over pairs.
struct Separable {
    /// The mean over the choices of the predictions, and its numerical standard error.
    mean: f64,
    error: f64,
    /// The sum for every choice; with draws but for the square of the differences between their products.
    by_choice: Vec<f64>,
    /// The largest share of one edge, as either of the two, in the sum of the sizes of its terms.
    share: f64,
}

/// The choices of the predictions: the given ones, or the planner's.
fn plans(
    model: &Model,
    given: Option<Vec<SplitPaths>>,
    value: &[f64],
    options: &TestOptions,
) -> Result<(Plan, Vec<Plan>)> {
    let own = PlanOptions {
        predictions: options.predictions,
        pairs: options.pairs,
        listed: options.listed,
        seed: options.seed,
        reroute: !options.kss_pairs,
        spent: [0; 2],
    };
    if let Some(given) = given {
        let mut plans = given
            .into_iter()
            .map(|paths| Plan::new(model, Some(paths), value, own))
            .collect::<Result<Vec<_>>>()?;
        if plans.is_empty() {
            return Err(BackendError::invalid("restriction_plan", "no predictions"));
        }
        let first = plans.remove(0);
        return Ok((first, plans));
    }
    let first = Plan::new(model, None, value, own)?;
    let edges = first.edges();
    let limits = [options.predictions.steps, options.listed]
        .map(|[fixed, by_edge]| fixed.saturating_add(by_edge.saturating_mul(edges as u64)));
    let mut spent = first.spent();
    let wanted = ChoiceOptions {
        exact: model.is_exact(),
        ..options.choices
    };
    let mut further: Vec<Plan> = Vec::new();
    for choice in 1..wanted.number(edges, spent, limits) {
        let own = PlanOptions { spent, ..own };
        let plan = Plan::further(model, value, own, (choice, wanted.seed))?;
        if (0..edges).any(|e| plan.one(e) != first.one(e)) {
            return Err(BackendError::invariant(
                "restriction_plan",
                "two choices of the predictions disagree on the units with one",
            ));
        }
        let [steps, listed] = plan.spent();
        spent = [steps, spent[1] + listed];
        further.push(plan);
    }
    Ok((first, further))
}

/// The ratios and leave-out factors of the fits without controls and, where they are not exact, the
/// projections for the entries of pairs.
fn geometry(model: &Model, options: &TestOptions) -> Result<(Ratios, Option<Projections>)> {
    let (ratios, found) = match Ratios::exact(model) {
        Some(ratios) => (ratios, None),
        None => {
            let found = Projections::new(model, options.probes, options.seed)?;
            (Ratios::projected(&found), Some(found))
        }
    };
    // The trace of a projection of rank r from p sign vectors has a variance of at most 2 r / p.
    let rank = model.rank as f64;
    let error = (ratios.trace - rank).abs();
    let limit = if model.is_exact() {
        1e-6 * rank
    } else {
        TRACE_LIMIT * (2.0 * rank / options.probes as f64).sqrt()
    };
    if error.is_nan() || error > limit {
        return Err(BackendError::new(
            ErrorCode::AccountingIdentityFailed,
            "restriction_test",
            format!(
                "the trace of the two fits is {}, not the rank {rank}",
                ratios.trace
            ),
        ));
    }
    Ok((ratios, found))
}

fn check_outcome(outcome: &[f64], records: usize) -> Result<()> {
    if outcome.len() != records || outcome.iter().any(|x| !x.is_finite()) {
        return Err(BackendError::invalid(
            "restriction_test",
            "the outcome needs one finite value per record",
        ));
    }
    Ok(())
}

/// The outcome of the retained records in the order of the sample, less their mean with `center`.
fn ordered(sample: &Sample, outcome: &[f64], center: bool) -> Vec<f64> {
    let mut y: Vec<f64> = sample.order.iter().map(|&i| outcome[i]).collect();
    if center {
        let mean = y.iter().sum::<f64>() / y.len() as f64;
        y.iter_mut().for_each(|y| *y -= mean);
    }
    y
}

#[cfg(test)]
mod tests;
