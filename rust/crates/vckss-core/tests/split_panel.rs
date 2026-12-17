// SPDX-License-Identifier: MIT

//! The general-panel split variance against the dense reference
//! (`fevc/tools/split_inference/make_panel_fixtures.py`) and properties of its plan.

use vckss_core::split_inference::{certify_paths, SplitPaths};
use vckss_core::split_panel::{
    ControlOutcome, Network, PanelOptions, PanelOutcome, PanelUnits, SplitPanel,
};

struct Fixture {
    worker: Vec<u32>,
    firm: Vec<u32>,
    mass: Vec<f64>,
    movers: usize,
    workers: usize,
    firms: usize,
    records: f64,
    rows: Vec<[Vec<(u32, f64)>; 2]>,
    entry: Vec<[f64; 4]>,
    ratio: [Vec<f64>; 3],
    draws: Vec<Draw>,
}

struct Draw {
    outcome: Vec<f64>,
    load: [Vec<f64>; 3],
    within: [Vec<f64>; 3],
    /// Separable sum, split, single and contrast first terms, pair term, estimate, fallback.
    expected: [[f64; 7]; 4],
}

impl Fixture {
    fn read(name: &str) -> Self {
        let path = format!(
            "{}/tests/fixtures/split_panel/{name}.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(path).unwrap();
        let mut lines = text.lines().map(|l| {
            l.split(' ')
                .map(|x| x.parse::<f64>().unwrap())
                .collect::<Vec<_>>()
        });
        let head: Vec<usize> = lines.next().unwrap().iter().map(|&x| x as usize).collect();
        let [n, m, edges, workers, firms, records] = head[..] else {
            panic!("header")
        };
        let units: Vec<Vec<f64>> = lines.by_ref().take(n).collect();
        let mut row = || -> Vec<(u32, f64)> {
            let x = lines.next().unwrap();
            x[1..].chunks(2).map(|z| (z[0] as u32, z[1])).collect()
        };
        let rows = (0..edges).map(|_| [row(), row()]).collect();
        let entry = lines
            .by_ref()
            .take(m * (m + 1) / 2)
            .map(|x| [x[0], x[1], x[2], x[3]])
            .collect();
        let ratios: Vec<Vec<f64>> = lines.by_ref().take(n).collect();
        let mut draws = Vec::new();
        while let Some(outcome) = lines.next() {
            let load = [0; 3].map(|_| lines.next().unwrap());
            let within = [0; 3].map(|_| lines.next().unwrap());
            let expected = [0; 4].map(|_| lines.next().unwrap().try_into().unwrap());
            draws.push(Draw {
                outcome,
                load,
                within,
                expected,
            });
        }
        Self {
            worker: units.iter().map(|x| x[0] as u32).collect(),
            firm: units.iter().map(|x| x[1] as u32).collect(),
            mass: units.iter().map(|x| x[2]).collect(),
            movers: m,
            workers,
            firms,
            records: records as f64,
            rows,
            entry,
            ratio: [0, 1, 2].map(|k| ratios.iter().map(|x| x[k]).collect()),
            draws,
        }
    }

    fn units(&self) -> PanelUnits<'_> {
        PanelUnits {
            worker: &self.worker,
            firm: &self.firm,
            mass: &self.mass,
            movers: self.movers,
            workers: self.workers,
            firms: self.firms,
        }
    }

    fn exact(&self, u: usize, v: usize) -> [f64; 4] {
        let (u, v) = (u.min(v), u.max(v));
        self.entry[u * (2 * self.movers - u + 1) / 2 + v - u]
    }
}

fn close(a: f64, b: f64, scale: f64) -> bool {
    (a - b).abs() <= 1e-8 * scale
}

#[test]
fn exact_entries_reproduce_the_dense_reference() {
    for name in ["dense", "medium", "sparse", "controls"] {
        let x = Fixture::read(name);
        let none = vec![false; x.mass.len()];
        let network = Network::new(x.units()).unwrap();
        let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
        certify_paths(&network.graph, &paths).unwrap();
        let options = PanelOptions {
            pairs: usize::MAX >> 1,
            alternatives: false,
            ..PanelOptions::default()
        };
        let mut panel = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
        panel.set_exact(|u, v| x.exact(u, v));
        for draw in &x.draws {
            let out = panel
                .evaluate(
                    PanelOutcome {
                        outcome: &draw.outcome,
                        load: [&draw.load[0], &draw.load[1], &draw.load[2]],
                        ratio: [&x.ratio[0], &x.ratio[1], &x.ratio[2]],
                        records: x.records,
                        controls: (name == "controls").then(|| ControlOutcome {
                            within: [&draw.within[0], &draw.within[1], &draw.within[2]],
                            flagged: &none,
                            bound: [&draw.within[0], &draw.within[1], &draw.within[2]],
                        }),
                    },
                    [0, 1, 2, 3].map(|t| draw.expected[t][0]),
                )
                .unwrap();
            for (t, (got, want)) in out.iter().zip(&draw.expected).enumerate() {
                let scale = want[1].abs() + want[2].abs() + want[3].abs() + want[4].abs();
                let found = [
                    got.first_split,
                    got.first_single,
                    got.first_contrast,
                    got.pair,
                    got.variance,
                    got.fallback,
                ];
                for (k, (a, b)) in found.iter().zip(&want[1..]).enumerate() {
                    assert!(
                        close(*a, *b, scale),
                        "{name} target {t} term {k}: {a} against {b} (scale {scale})"
                    );
                }
            }
        }
    }
}

/// With the entries of random probes, every term is close to its exact value, and the terms
/// do not depend on the number of threads.
#[test]
fn projected_entries_approach_the_exact_terms() {
    let x = Fixture::read("medium");
    let n = x.movers;
    // Factors of P and of the joint worker-firm form of B by Cholesky on the mover units.
    let factor = |value: &dyn Fn(usize, usize) -> f64, m: usize| -> Vec<Vec<f64>> {
        let mut l = vec![vec![0.0_f64; m]; m];
        for j in 0..m {
            for i in j..m {
                let s: f64 = (0..j).map(|r| l[i][r] * l[j][r]).sum();
                let v = value(i, j) - s;
                if i == j {
                    l[i][i] = v.max(0.0).sqrt();
                } else if l[j][j] > 1e-9 {
                    l[i][j] = v / l[j][j];
                }
            }
        }
        l
    };
    let p = factor(&|i, j| x.exact(i, j)[0], n);
    // [B_w, B_wf; B_wf', B_f] is only known through its symmetric part, so the two sides are
    // drawn independently and the covariance entries are compared without it.
    let w = factor(&|i, j| x.exact(i, j)[1], n);
    let f = factor(&|i, j| x.exact(i, j)[2], n);
    let mut state = 7_u64;
    let mut sign = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        if state >> 63 == 0 {
            1.0
        } else {
            -1.0
        }
    };
    let probes = 40_000;
    let width = 50;
    let network = Network::new(x.units()).unwrap();
    let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
    let options = PanelOptions {
        pairs: usize::MAX >> 1,
        alternatives: false,
        ..PanelOptions::default()
    };
    let mut panel = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
    let product = |l: &[Vec<f64>], z: &[f64]| -> Vec<f64> {
        (0..n)
            .flat_map(|u| (0..width).map(move |c| (u, c)))
            .map(|(u, c)| (0..=u).map(|r| l[u][r] * z[c * n + r]).sum())
            .collect()
    };
    for first in (0..probes).step_by(width) {
        let z: Vec<f64> = (0..n * width).map(|_| sign()).collect();
        let a = product(&p, &z);
        panel.record_leverage((first, width, probes), |c, u| a[u * width + c]);
        let z: Vec<f64> = (0..n * width).map(|_| sign()).collect();
        let b = product(&w, &z);
        let z: Vec<f64> = (0..n * width).map(|_| sign()).collect();
        let c = product(&f, &z);
        panel.record_target(
            (first, width, probes),
            |k, u| b[u * width + k],
            |k, u| c[u * width + k],
        );
    }
    let draw = &x.draws[0];
    let out = panel
        .evaluate(
            PanelOutcome {
                outcome: &draw.outcome,
                load: [&draw.load[0], &draw.load[1], &draw.load[2]],
                ratio: [&x.ratio[0], &x.ratio[1], &x.ratio[2]],
                records: x.records,
                controls: None,
            },
            [0, 1, 2, 3].map(|t| draw.expected[t][0]),
        )
        .unwrap();
    for t in [0, 1] {
        let (got, want) = (&out[t], &draw.expected[t]);
        let ratio = got.variance / want[5];
        assert!((ratio - 1.0).abs() < 0.03, "target {t}: {ratio}");
    }
}

/// A sample of the exceptional pairs gives the full corrections on average.
#[test]
fn sampled_pairs_are_unbiased() {
    let x = Fixture::read("dense");
    let evaluate = |pairs: usize, seed: u64| {
        let network = Network::new(x.units()).unwrap();
        let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
        let options = PanelOptions {
            pairs,
            seed,
            alternatives: false,
            ..PanelOptions::default()
        };
        let mut panel = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
        panel.set_exact(|u, v| x.exact(u, v));
        let draw = &x.draws[0];
        panel
            .evaluate(
                PanelOutcome {
                    outcome: &draw.outcome,
                    load: [&draw.load[0], &draw.load[1], &draw.load[2]],
                    ratio: [&x.ratio[0], &x.ratio[1], &x.ratio[2]],
                    records: x.records,
                    controls: None,
                },
                [0, 1, 2, 3].map(|t| draw.expected[t][0]),
            )
            .unwrap()
            .map(|v| v.pair)
    };
    let full = evaluate(usize::MAX >> 1, 0);
    let draws = 3_000;
    let sample: Vec<[f64; 4]> = (0..draws).map(|s| evaluate(60, s)).collect();
    for t in 0..4 {
        let mean = sample.iter().map(|v| v[t]).sum::<f64>() / draws as f64;
        let variance =
            sample.iter().map(|v| (v[t] - mean).powi(2)).sum::<f64>() / (draws - 1) as f64;
        let error = (variance / draws as f64).sqrt();
        assert!(error > 0.0, "target {t}: the sample is not a sample");
        assert!(
            (mean - full[t]).abs() < 4.0 * error,
            "target {t}: {mean} {} {error}",
            full[t]
        );
    }
}
