// SPDX-License-Identifier: MIT

//! Native two-period match-bound route against the dense reference
//! (fevc/tools/split_inference/make_match_fixtures.py).

use std::collections::HashMap;
use std::path::PathBuf;

use vckss_core::split_inference::levels::{
    match_bound_diagnostic, BOUNDED, DIAGNOSTIC_KERNELS, KERNEL_NAMES, U_VARIANTS,
};
use vckss_core::split_inference::{match_bounds, Center, LevelRows, MatchBoundOptions};

struct Fixture {
    firms: usize,
    f1: Vec<u32>,
    f2: Vec<u32>,
    y1: Vec<f64>,
    y2: Vec<f64>,
    values: HashMap<String, Vec<f64>>,
}

fn read(name: &str) -> Fixture {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/match_bounds")
        .join(name);
    let mut f = Fixture {
        firms: 0,
        f1: vec![],
        f2: vec![],
        y1: vec![],
        y2: vec![],
        values: HashMap::new(),
    };
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let nums = || -> Vec<f64> { parts[1..].iter().map(|x| x.parse().unwrap()).collect() };
        match parts[0] {
            "firms" => f.firms = parts[1].parse().unwrap(),
            "f1" => f.f1 = parts[1..].iter().map(|x| x.parse().unwrap()).collect(),
            "f2" => f.f2 = parts[1..].iter().map(|x| x.parse().unwrap()).collect(),
            "y1" => f.y1 = nums(),
            "y2" => f.y2 = nums(),
            tag => {
                f.values.insert(tag.to_string(), nums());
            }
        }
    }
    f
}

fn close(label: &str, got: f64, want: f64, rel: f64) {
    assert!(
        (got - want).abs() <= rel * want.abs().max(1e-12) + 1e-13,
        "{label}: native {got:.15e} reference {want:.15e}"
    );
}

fn rows(f: &Fixture) -> LevelRows<'_> {
    LevelRows {
        firm1: &f.f1,
        firm2: &f.f2,
        y1: &f.y1,
        y2: &f.y2,
        n_firms: f.firms,
    }
}

#[test]
fn match_bounds_reproduce_the_dense_reference() {
    for name in ["match_00.txt", "match_01.txt", "match_02.txt"] {
        let f = read(name);
        let settings = [
            ("fit", MatchBoundOptions::default()),
            (
                "blend",
                MatchBoundOptions {
                    fit_weight: 0.75,
                    center: Center::Grand,
                    ..MatchBoundOptions::default()
                },
            ),
            (
                "eta",
                MatchBoundOptions {
                    eta: 0.5,
                    ..MatchBoundOptions::default()
                },
            ),
            (
                "offset",
                MatchBoundOptions {
                    year_offset: true,
                    ..MatchBoundOptions::default()
                },
            ),
            (
                "shrink",
                MatchBoundOptions {
                    shrink: 0.25,
                    ..MatchBoundOptions::default()
                },
            ),
        ];
        for (tag, options) in settings {
            let out = match_bounds(&rows(&f), options).unwrap();
            // The designs are leave-one-out connected: nothing is pruned.
            assert!(out.keep.iter().all(|&k| k), "{name}: pruning");
            let est = &f.values[&format!("estimate_{tag}")];
            for k in 0..6 {
                close(
                    &format!("{name} {tag} {}", KERNEL_NAMES[k]),
                    out.estimate[k],
                    est[k],
                    1e-8,
                );
            }
            let bound = &f.values[&format!("bound_{tag}")];
            for i in 0..BOUNDED * BOUNDED {
                close(
                    &format!("{name} {tag} bound[{i}]"),
                    out.bound[i],
                    bound[i],
                    1e-7,
                );
            }
            close(
                &format!("{name} {tag} within-match"),
                out.within_match[5],
                f.values[&format!("within_{tag}")][0],
                1e-10,
            );
            close(
                &format!("{name} {tag} offset"),
                out.year_offset,
                f.values[&format!("offset_{tag}")][0],
                1e-8,
            );
            // Certificates: the first five kernels are match-hollow; the all-worker worker
            // variance is not when the design has stayers; the signal identity holds.
            assert!(out.eligible[..5].iter().all(|&e| e));
            assert_eq!(out.eligible[5], out.stayers == 0);
            assert!(
                out.signal_error < 1e-8,
                "{name}: signal {}",
                out.signal_error
            );
            // Variance of the sum on movers through the joint contrast.
            let c = [0.0, 0.0, 1.0, 1.0, 2.0];
            let want: f64 = (0..5)
                .map(|a| (0..5).map(|d| c[a] * bound[a * 5 + d] * c[d]).sum::<f64>())
                .sum();
            close(
                &format!("{name} {tag} sum bound"),
                out.sum_movers.1,
                want,
                1e-7,
            );
            close(
                &format!("{name} {tag} sum estimate"),
                out.sum_movers.0,
                est[2] + est[3] + 2.0 * est[4],
                1e-8,
            );
        }
    }
}

#[test]
fn point_only_skips_the_bound_and_keeps_the_points() {
    let f = read("match_02.txt");
    let full = match_bounds(&rows(&f), MatchBoundOptions::default()).unwrap();
    let point = match_bounds(
        &rows(&f),
        MatchBoundOptions {
            point_only: true,
            ..MatchBoundOptions::default()
        },
    )
    .unwrap();
    assert_eq!(full.estimate, point.estimate);
    assert!(point.bound.iter().all(|v| v.is_nan()) && point.sum_movers.1.is_nan());
    assert!(full.bound.iter().all(|v| v.is_finite()));
    // The joint bound is positive semidefinite: every 2 x 2 principal minor is nonnegative.
    for a in 0..5 {
        for c in 0..5 {
            let det = full.bound[a * 5 + a] * full.bound[c * 5 + c] - full.bound[a * 5 + c].powi(2);
            assert!(det >= -1e-12 * full.bound[a * 5 + a] * full.bound[c * 5 + c]);
        }
    }
}

#[test]
fn bridges_are_pruned_and_invalid_settings_refused() {
    // A triangle with one pendant mover: the pendant is a bridge and leaves the sample.
    let (f1, f2) = (vec![0, 1, 2, 0, 1, 2, 2, 0], vec![1, 2, 0, 1, 2, 0, 3, 0]);
    let y1: Vec<f64> = (0..8).map(|k| 0.1 * k as f64).collect();
    let y2: Vec<f64> = (0..8).map(|k| 0.3 - 0.07 * k as f64).collect();
    let w = LevelRows {
        firm1: &f1,
        firm2: &f2,
        y1: &y1,
        y2: &y2,
        n_firms: 4,
    };
    let out = match_bounds(&w, MatchBoundOptions::default()).unwrap();
    assert_eq!((out.movers, out.stayers, out.firms), (6, 1, 3));
    assert!(!out.keep[6] && out.keep[7]);
    for bad in [
        MatchBoundOptions {
            fit_weight: 1.5,
            ..MatchBoundOptions::default()
        },
        MatchBoundOptions {
            eta: 0.0,
            ..MatchBoundOptions::default()
        },
    ] {
        assert!(match_bounds(&w, bad).is_err());
    }
}

fn omega(f: &Fixture) -> Vec<[f64; 3]> {
    f.values["omega"]
        .chunks(3)
        .map(|c| [c[0], c[1], c[2]])
        .collect()
}

#[test]
fn known_mean_diagnostic_reproduces_the_dense_reference() {
    let f = read("diagnostic_00.txt");
    let shrink = f.values["shrink"][0];
    let options = MatchBoundOptions {
        shrink,
        ..MatchBoundOptions::default()
    };
    let (mu1, mu2, om) = (&f.values["mu1"], &f.values["mu2"], omega(&f));
    let out = match_bound_diagnostic(&rows(&f), mu1, mu2, &om, options).unwrap();
    // The bridge mover and the stayer at the pendant firm leave the sample.
    let keep: Vec<bool> = f.values["keep"].iter().map(|&k| k == 1.0).collect();
    assert_eq!(out.keep, keep);
    assert!(out.load_error < 1e-8, "load error {}", out.load_error);
    for (k, name) in DIAGNOSTIC_KERNELS.iter().enumerate() {
        let want = &f.values[&format!("diag_{name}")];
        let kd = &out.kernels[k];
        let mut got = vec![
            kd.estimate,
            kd.theta,
            kd.l[0],
            kd.l[1],
            kd.qhat[0],
            kd.qhat[1],
        ];
        got.extend(kd.u.iter().flatten());
        let mut labels = vec![
            "T",
            "theta",
            "L_mover",
            "L_stayer",
            "Qhat_mover",
            "Qhat_stayer",
        ]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
        for v in U_VARIANTS {
            labels.push(format!("U_{v}_mover"));
            labels.push(format!("U_{v}_stayer"));
        }
        assert_eq!(got.len(), want.len());
        for i in 0..got.len() {
            close(&format!("{name} {}", labels[i]), got[i], want[i], 1e-7);
        }
    }
    // The feasible variants are the diagonal of match_bounds' joint bound with that predictor.
    for (v, opts) in [(2, MatchBoundOptions::default()), (3, options)] {
        let mb = match_bounds(&rows(&f), opts).unwrap();
        assert_eq!(mb.keep, keep);
        for k in 0..6 {
            let (est, bound) = if k < BOUNDED {
                (mb.estimate[k], mb.bound[k * BOUNDED + k])
            } else {
                mb.sum_movers
            };
            let kd = &out.kernels[k];
            close(&format!("{k} estimate"), kd.estimate, est, 1e-12);
            close(
                &format!("{k} {}", U_VARIANTS[v]),
                kd.u[v][0] + kd.u[v][1],
                bound,
                1e-12,
            );
        }
    }
    // With fit weight 1 a mover's max term never exceeds its two match terms.
    for kd in &out.kernels {
        assert!(kd.u[5][0] <= kd.u[2][0] && kd.u[4][0] <= kd.u[1][0]);
        assert_eq!(kd.u[5][1], kd.u[2][1]);
    }
}

#[test]
fn diagnostic_refuses_a_year_offset_and_dependent_mover_records() {
    let f = read("diagnostic_00.txt");
    let (mu1, mu2) = (&f.values["mu1"], &f.values["mu2"]);
    let good = omega(&f);
    let offset = MatchBoundOptions {
        year_offset: true,
        ..MatchBoundOptions::default()
    };
    assert!(match_bound_diagnostic(&rows(&f), mu1, mu2, &good, offset).is_err());
    let mover = (0..f.f1.len()).find(|&i| f.f1[i] != f.f2[i]).unwrap();
    let mut bad = good.clone();
    bad[mover][2] = 0.1 * (bad[mover][0] * bad[mover][1]).sqrt();
    assert!(
        match_bound_diagnostic(&rows(&f), mu1, mu2, &bad, MatchBoundOptions::default()).is_err()
    );
    assert!(match_bound_diagnostic(
        &rows(&f),
        &mu1[1..],
        mu2,
        &good,
        MatchBoundOptions::default()
    )
    .is_err());
}

#[test]
fn reported_max_bound_equals_the_diagnostic_max_variant() {
    use vckss_core::split_inference::levels::{match_bound_diagnostic, MAX_JUSTIFIED};
    let f = read("diagnostic_00.txt");
    let (mu1, mu2) = (&f.values["mu1"], &f.values["mu2"]);
    let om = omega(&f);
    for shrink in [0.0, 1.0] {
        let options = MatchBoundOptions {
            shrink,
            ..MatchBoundOptions::default()
        };
        let out = match_bounds(&rows(&f), options).unwrap();
        let d = match_bound_diagnostic(&rows(&f), mu1, mu2, &om, options).unwrap();
        for k in 0..BOUNDED {
            // Variant 6 is shrink_max (the existing blend with the options' fit weight).
            let want = d.kernels[k].u[6][0] + d.kernels[k].u[6][1];
            if MAX_JUSTIFIED[k] {
                close(
                    &format!("max bound {k} shrink {shrink}"),
                    out.max_bound[k],
                    want,
                    1e-9,
                );
            } else {
                assert!(out.max_bound[k].is_nan());
            }
        }
    }
}
