// SPDX-License-Identifier: MIT

//! The kernel of the joint estimate between two units, on a small panel.
//!
//! With the controls fitted jointly the loads of the first term are those of the joint estimate. The pair
//! term takes out the products of the errors of two units that the first term holds twice, so it needs the
//! kernel of the same estimate. The two-way kernel is close to it on panels of ordinary shape; where a
//! few controls carry the noise of a few matches it can take out more than the first term holds.
//!
//! The estimate is y'C y with C = B - (D M + M D') / 2 on the records, B, M and D its plug-in matrix, its
//! residual maker and the blocks of its correction. With W the controls net of the worker and firm
//! effects in a basis in which they are orthonormal, the joint matrices are the two-way ones less
//! products with W. Along the unit vectors c_u of the scaled unit sums, for two units u and v,
//!     c_u'C c_v = b_uv + (a_u + a_v) P_uv / 2 + w_u'z_v + w_v'z_u,    a_u = c_u'D_u c_u,
//!     w_u = W_u'c_u,    z_u = R'H R w_u / 2 - R'H x_u + W_u'D_u'c_u / 2,
//! with b and P the two-way entries and R'H of `Exact`. The two-way kernel has the two-way ratio in place
//! of a_u and no products with w. No solve is needed: two vectors over the controls for every unit give
//! the difference for every pair.
//!
//! The two matches of a two-match worker keep the two-way entry, and so do two records of stayers: the
//! rules for these rest on known entries.

use rayon::prelude::*;

use super::split_panel_attachment::JointFit;
use super::split_panel_exact::{inner, Exact};
use super::*;
use crate::residual_noise::ControlAdjustment;
use crate::split_panel::{FIRM, TARGETS};

const NONE: u32 = u32::MAX;

/// What the difference of the kernels rests on.
pub(super) struct Inputs<'a> {
    pub(super) exact: &'a Exact,
    pub(super) problem: &'a CompressedProblem,
    pub(super) plan: &'a MatchPlan,
    pub(super) panel: &'a SplitPanel,
    pub(super) movers: usize,
    pub(super) control: &'a ControlAdjustment,
    /// L with L L' the inverse of the cross product of the residualized controls.
    pub(super) factor: &'a [f64],
    pub(super) fit: &'a JointFit,
    /// The two-way ratios.
    pub(super) ratios: &'a [Vec<f64>; PRIMITIVE_TARGETS],
}

/// By unit and primitive target: a_u less the two-way ratio, w_u, z_u, and what the centring adds.
pub(super) struct JointPairs {
    movers: usize,
    controls: usize,
    /// The other match of a two-match worker, and the unit's coefficient in the contrast of the two.
    partner: Vec<u32>,
    contrast: Vec<f64>,
    root: Vec<f64>,
    records: f64,
    ratio: [Vec<f64>; PRIMITIVE_TARGETS],
    net: Vec<f64>,
    image: [Vec<f64>; PRIMITIVE_TARGETS],
    /// M_J D'1 less M_0 (r times the roots) along the units, for the centred correction outcome.
    level: [Vec<f64>; PRIMITIVE_TARGETS],
    /// w, z and the level of the firm variance on the contrasts of the two-match workers.
    lifted: [Vec<f64>; 3],
}

/// The part of `x`, `width` numbers for every unit, along the contrasts of the two-match workers.
fn lift(x: &[f64], width: usize, partner: &[u32], contrast: &[f64]) -> Vec<f64> {
    let mut out = x.to_vec();
    if width == 0 {
        return out;
    }
    for (u, out) in out.chunks_mut(width).enumerate() {
        if partner[u] == NONE {
            continue;
        }
        let v = partner[u] as usize;
        for (k, out) in out.iter_mut().enumerate() {
            let value = contrast[u] * x[u * width + k] + contrast[v] * x[v * width + k];
            *out = contrast[u] * value;
        }
    }
    out
}

impl JointPairs {
    /// `centered` is the product M_J D'1 of the joint fit along the unit sums where the outcome of the
    /// correction is centred.
    pub(super) fn new(
        inputs: &Inputs<'_>,
        centered: Option<&[Vec<f64>; PRIMITIVE_TARGETS]>,
    ) -> Result<Self> {
        let Inputs {
            exact,
            problem,
            plan,
            panel,
            movers,
            control,
            factor,
            fit,
            ratios,
        } = *inputs;
        let (q, units, mass) = (control.controls, plan.rows.len(), panel.mass());
        let missing = || {
            BackendError::invariant(
                "split_panel_joint_pairs",
                "the kernel of the joint estimate lost its exact geometry",
            )
        };
        let basis = |x: &dyn Fn(usize) -> f64| -> Vec<f64> {
            (0..q)
                .map(|j| (j..q).map(|k| x(k) * factor[k * q + j]).sum())
                .collect()
        };
        let mut partner = vec![NONE; units];
        let mut contrast = vec![1.0; units];
        for &[a, b] in panel.network().edge_units.iter().filter(|x| x[1] != NONE) {
            let [m, n] = [a, b].map(|u| mass[u as usize]);
            (partner[a as usize], partner[b as usize]) = (b, a);
            contrast[a as usize] = (n / (m + n)).sqrt();
            contrast[b as usize] = -(m / (m + n)).sqrt();
        }
        let net: Vec<f64> = (0..units)
            .flat_map(|u| basis(&|k| control.residualized[k * units + u]))
            .collect();
        // The units within which a control varies, whose blocks D_u are matrices.
        let mut block = vec![None; units];
        for part in fit.blocks.iter().flat_map(|x| &x.block) {
            if part.level.iter().any(|x| x.len() != q) {
                return Err(missing());
            }
            block[part.unit] = Some(part);
        }
        let mut ratio: [Vec<f64>; PRIMITIVE_TARGETS] = core::array::from_fn(|_| Vec::new());
        let mut image = ratio.clone();
        for t in 0..PRIMITIVE_TARGETS {
            let found: Vec<Option<(f64, Vec<f64>)>> = panel.install(|| {
                (0..units)
                    .into_par_iter()
                    .map(|u| {
                        let (w, root) = (&net[u * q..(u + 1) * q], mass[u].sqrt());
                        // a_u and W_u'D_u'c_u.
                        let (own, moved) = match block[u] {
                            Some(part) => {
                                (part.ones[t] / root, basis(&|k| part.level[t][k] / root))
                            }
                            None => {
                                let own = fit.ratio[t][u];
                                (own, w.iter().map(|w| own * w).collect())
                            }
                        };
                        let [cross, square] = exact.of_controls(problem, t, (plan.cell[u], w))?;
                        let image = (0..q)
                            .map(|k| 0.5 * (square[k] + moved[k]) - root * cross[k])
                            .collect();
                        Some((own - ratios[t][u], image))
                    })
                    .collect()
            });
            for found in found {
                let (own, row) = found.ok_or_else(missing)?;
                ratio[t].push(own);
                image[t].extend(row);
            }
        }
        let root: Vec<f64> = mass.iter().map(|m| m.sqrt()).collect();
        let level = core::array::from_fn(|t| {
            let Some(joint) = centered else {
                return vec![0.0; units];
            };
            let own: Vec<f64> = ratios[t].iter().zip(&root).map(|(r, s)| r * s).collect();
            let own = exact.residual(problem, plan, &own);
            joint[t].iter().zip(&own).map(|(a, b)| a - b).collect()
        });
        let level: [Vec<f64>; PRIMITIVE_TARGETS] = level;
        let lifted = [
            lift(&net, q, &partner, &contrast),
            lift(&image[FIRM], q, &partner, &contrast),
            lift(&level[FIRM], 1, &partner, &contrast),
        ];
        let out = Self {
            movers,
            controls: q,
            partner,
            contrast,
            records: mass.iter().sum(),
            root,
            ratio,
            net,
            image,
            level,
            lifted,
        };
        let numbers = [&out.net, &out.lifted[0], &out.lifted[1], &out.lifted[2]];
        let numbers = numbers.into_iter().chain(&out.ratio).chain(&out.image);
        if numbers.chain(&out.level).flatten().any(|x| !x.is_finite()) {
            return Err(nonfinite("the kernel of the joint estimate is nonfinite"));
        }
        Ok(out)
    }

    /// Whether the entry of units `u` and `v` is that of the joint estimate.
    pub(super) fn applies(&self, u: usize, v: usize) -> bool {
        u != v && self.partner[u] != v as u32 && u.min(v) < self.movers
    }

    /// The joint entry less the two-way one for the worker variance, the firm variance and the covariance,
    /// and for the firm variance on the contrasts of the two-match workers: the products of wage changes of
    /// a worker's two matches stand for both. `leverage` is the two-way P between two units. With
    /// `centered` the entries are those of the estimate with a centred correction outcome.
    pub(super) fn change(
        &self,
        (u, v): (usize, usize),
        leverage: impl Fn(usize, usize) -> f64,
        centered: bool,
    ) -> [f64; 4] {
        if !self.applies(u, v) {
            return [0.0; 4];
        }
        // The same sums for either order of the two.
        let (u, v) = (u.min(v), u.max(v));
        let q = self.controls;
        let row = |u: usize| u * q..(u + 1) * q;
        let cross =
            |w: &[f64], z: &[f64]| inner(&w[row(u)], &z[row(v)]) + inner(&w[row(v)], &z[row(u)]);
        let level = |x: &[f64], [s, r]: [f64; 2]| {
            if centered {
                0.5 * (s * x[v] + r * x[u]) / self.records
            } else {
                0.0
            }
        };
        let p = leverage(u, v);
        let roots = [self.root[u], self.root[v]];
        let [w, f, c] = core::array::from_fn(|t| {
            cross(&self.net, &self.image[t])
                + 0.5 * (self.ratio[t][u] + self.ratio[t][v]) * p
                + level(&self.level[t], roots)
        });
        let partner = |u: usize| Some(self.partner[u]).filter(|&x| x != NONE);
        if partner(u).is_none() && partner(v).is_none() {
            return [w, f, c, f];
        }
        let cell = |u: usize| core::iter::once(u).chain(partner(u).map(|x| x as usize));
        let mut sum = 0.0;
        for a in cell(u) {
            for b in cell(v) {
                let scale = self.contrast[a] * self.contrast[b];
                sum += scale * (self.ratio[FIRM][a] + self.ratio[FIRM][b]) * leverage(a, b);
            }
        }
        // The roots of the masses of two matches have no part along their contrast.
        let root = |u: usize| partner(u).map_or(self.root[u], |_| 0.0);
        let [net, image, own] = &self.lifted;
        let lifted = cross(net, image)
            + 0.5 * self.contrast[u] * self.contrast[v] * sum
            + level(own, [root(u), root(v)]);
        [w, f, c, lifted]
    }

    /// The weights of the units in the leading scores of the joint fit as they stand for the modes in the
    /// entries between two units: those of the firm variance along the contrasts.
    pub(super) fn between(&self, weight: [&[f64]; TARGETS]) -> [Vec<f64>; TARGETS] {
        let mut out = weight.map(<[f64]>::to_vec);
        out[FIRM] = lift(weight[FIRM], 1, &self.partner, &self.contrast);
        out
    }
}
