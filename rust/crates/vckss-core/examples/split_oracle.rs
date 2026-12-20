// SPDX-License-Identifier: MIT

//! Known-DGP oracle for the two-period firm variance with a year change (fevc_split's
//! default): exact sampling variance of the fixed-offset estimate, the first-order variance
//! of the estimated year change, and the q = 1 covariance of the leading score and the
//! remainder, all from the true means and variances.
//!
//! Input: tab-separated lines `firm1 firm2 mu_dy var_dy` per worker (stayers have
//! firm1 == firm2). Prints aggregate `key<TAB>value` lines only.
//!
//! cargo run --release -p vckss-core --example split_oracle -- FILE [--threads T]

use std::collections::HashMap;

use vckss_core::parallel::compensated_sum;
use vckss_core::split_inference::driver::{leave_one_out_set, with_threads};
use vckss_core::split_inference::estimator::true_variance_parts;
use vckss_core::split_inference::nuisance::year_terms;
use vckss_core::split_inference::q1::leading_firm_direction;
use vckss_core::split_inference::{KernelContext, LaplacianSolver, Target};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let threads = args
        .iter()
        .position(|a| a == "--threads")
        .map(|k| args[k + 1].parse().unwrap())
        .unwrap_or(0);
    let text = std::fs::read_to_string(&args[1]).expect("input");
    let mut ids: HashMap<i64, u32> = HashMap::new();
    let mut id = |x: i64| -> u32 {
        let n = ids.len() as u32;
        *ids.entry(x).or_insert(n)
    };
    let (mut f1, mut f2, mut mu, mut var) = (vec![], vec![], vec![], vec![]);
    for line in text.lines() {
        let p: Vec<&str> = line.split('\t').collect();
        f1.push(id(p[0].parse::<f64>().unwrap() as i64));
        f2.push(id(p[1].parse::<f64>().unwrap() as i64));
        mu.push(p[2].parse::<f64>().unwrap());
        var.push(p[3].parse::<f64>().unwrap());
    }
    let n_ids = ids.len();
    with_threads(threads, || run(&f1, &f2, &mu, &var, n_ids)).unwrap();
}

fn run(f1: &[u32], f2: &[u32], mu: &[f64], var: &[f64], n_ids: usize) {
    let movers: Vec<usize> = (0..f1.len()).filter(|&i| f1[i] != f2[i]).collect();
    let t0: Vec<u32> = movers.iter().map(|&i| f1[i]).collect();
    let h0: Vec<u32> = movers.iter().map(|&i| f2[i]).collect();
    let (keep, map, nf) = leave_one_out_set(n_ids, &t0, &h0);
    let (mut tail, mut head, mut mum, mut vm) = (vec![], vec![], vec![], vec![]);
    for (k, &i) in movers.iter().enumerate() {
        if keep[k] {
            tail.push(map[t0[k] as usize]);
            head.push(map[h0[k] as usize]);
            mum.push(mu[i]);
            vm.push(var[i]);
        }
    }
    let mut mass = vec![0.0; nf];
    for (&a, &b) in tail.iter().zip(&head) {
        mass[a as usize] += 1.0;
        mass[b as usize] += 1.0;
    }
    let (mut mus, mut vs) = (vec![], vec![]);
    for i in 0..f1.len() {
        if f1[i] == f2[i] && map[f1[i] as usize] != u32::MAX {
            mass[map[f1[i] as usize] as usize] += 2.0;
            mus.push(mu[i]);
            vs.push(var[i]);
        }
    }
    let solver = LaplacianSolver::new(nf, &tail, &head, 1e-12).unwrap();
    let target = Target::firm_variance(mass).unwrap();
    let ctx = KernelContext {
        tail: &tail,
        head: &head,
        solver: &solver,
        target: &target,
    };
    let terms = year_terms(&ctx, &mum, &mus).unwrap();
    // True year change: the stayers' common mean.
    let delta = mus.iter().sum::<f64>() / mus.len() as f64;
    let mup: Vec<f64> = mum.iter().map(|m| m - delta).collect();
    let (tv, cmu) = true_variance_parts(&ctx, &mup, &vm).unwrap();
    let h = |w: usize| terms.h_mover(w);
    let n = tail.len();
    let var_delta = compensated_sum(&(0..n).map(|w| h(w) * h(w) * vm[w]).collect::<Vec<_>>())
        + vs.iter().sum::<f64>() / (terms.s_c * terms.s_c);
    let cov = |t: &[f64]| compensated_sum(&(0..n).map(|w| t[w] * h(w) * vm[w]).collect::<Vec<_>>());
    let g = -2.0 * compensated_sum(&cmu);
    let v_delta = g * g * var_delta + 4.0 * g * cov(&cmu);
    let out = |k: &str, v: f64| println!("{k}\t{v:.17e}");
    out("movers", n as f64);
    out("stayers", mus.len() as f64);
    out("firms", nf as f64);
    out("delta", delta);
    out("theta", tv.theta);
    out("v_fixed", tv.variance);
    out("v_linear", tv.linear);
    out("v_quadratic", tv.quadratic);
    out("var_delta", var_delta);
    out("v_delta", v_delta);
    out("v_total", tv.variance + v_delta);
    let lead = leading_firm_direction(&ctx, 80, 1e-10, 256, 5).unwrap();
    let w = &lead.w;
    let target1 = target.deflated(lead.deflation.clone()).unwrap();
    let ctx1 = KernelContext {
        tail: &tail,
        head: &head,
        solver: &solver,
        target: &target1,
    };
    let (tv1, c1mu) = true_variance_parts(&ctx1, &mup, &vm).unwrap();
    let lambda = lead.deflation.lambda;
    let b = compensated_sum(&(0..n).map(|i| w[i] * mup[i]).collect::<Vec<_>>());
    let s11 = compensated_sum(&(0..n).map(|i| w[i] * w[i] * vm[i]).collect::<Vec<_>>());
    let s12 = 2.0 * compensated_sum(&(0..n).map(|i| w[i] * c1mu[i] * vm[i]).collect::<Vec<_>>());
    let s22 = tv1.variance;
    let (gb, cb) = (-w.iter().sum::<f64>(), cov(w));
    let (g1, c1) = (-2.0 * compensated_sum(&c1mu), 2.0 * cov(&c1mu));
    out("q1_lambda", lambda);
    out("q1_second", lead.second);
    out("q1_share", lead.share());
    out("q1_tail", lead.tail);
    out("q1_tail_mcse", lead.tail_mcse);
    out("q1_residual", lead.residual);
    out("q1_max_w2", w.iter().map(|x| x * x).fold(0.0, f64::max));
    out("q1_b", b);
    out("q1_theta1", tv1.theta);
    out("q1_identity", (tv.theta - lambda * b * b - tv1.theta).abs());
    out("q1_s11", s11);
    out("q1_s12", s12);
    out("q1_s22", s22);
    out("q1_s11_delta", s11 + gb * gb * var_delta + 2.0 * gb * cb);
    out(
        "q1_s12_delta",
        s12 + gb * g1 * var_delta + cb * g1 + gb * c1,
    );
    out("q1_s22_delta", s22 + g1 * g1 * var_delta + 2.0 * g1 * c1);
    // Variance share of the leading direction, as fevc's rule computes it.
    let lead_var = 4.0 * lambda * lambda * b * b * s11 + 2.0 * lambda * lambda * s11 * s11;
    out("q1_variance_share", lead_var / tv.variance);
}
