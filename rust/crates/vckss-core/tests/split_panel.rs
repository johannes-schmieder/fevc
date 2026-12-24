// SPDX-License-Identifier: MIT

//! The general-panel split variance against the dense reference
//! (`fevc/tools/split_inference/make_panel_fixtures.py`) and properties of its plan.

use vckss_core::error::{ErrorCode, Result};
use vckss_core::split_inference::{certify_paths, SplitPaths};
use vckss_core::split_panel::{
    combine, ControlOutcome, Leading, Network, OwnControls, PanelOptions, PanelOutcome,
    PanelReport, PanelUnits, PredictionOptions, Sensitivity, SensitivityInput, SensitivityStatus,
    SplitPanel, StayerBlocks, StayerForms, Weights,
};

struct Fixture {
    worker: Vec<u32>,
    firm: Vec<u32>,
    mass: Vec<f64>,
    /// Units within which a control varies.
    varies: Vec<bool>,
    movers: usize,
    workers: usize,
    firms: usize,
    records: f64,
    rows: Vec<[Vec<(u32, f64)>; 2]>,
    entry: Vec<[f64; 4]>,
    /// With controls, the kernel of the joint estimate for the same pairs: the three primitive targets, and the
    /// firm variance on the contrasts of the two-match workers.
    joint: Vec<[f64; 4]>,
    ratio: [Vec<f64>; 4],
    maker_inverse: Vec<f64>,
    /// Eigenvalue, unit weights and ratios of the remainder of every target.
    direction: Vec<(f64, Vec<f64>, Vec<f64>)>,
    draws: Vec<Draw>,
}

struct Draw {
    outcome: Vec<f64>,
    left_out: Vec<f64>,
    load: [Vec<f64>; 4],
    within: [Vec<f64>; 4],
    /// Separable sum, split, single and contrast first terms, pair term, estimate, fallback.
    expected: [[f64; 7]; 4],
    /// Loads of the remainders, their separable sums, and the covariance of the leading score
    /// with the remainder: estimate and bound.
    leading: Vec<(Vec<f64>, [f64; 7])>,
    /// With controls: units flagged for the leverage of the controls, the numbers whose squares
    /// replace their parts, and the terms with these flags.
    flagged: Option<(Vec<bool>, [Vec<f64>; 4], [[f64; 7]; 4])>,
    blocks: BlockDraw,
    /// Every match of a two-match worker with its own square, with independent records of the
    /// stayers and then with the stayers as blocks, and the flags in place: contrast first term,
    /// estimate and fallback; and the 11, 12 and 22 entries with the leading score.
    single: Vec<([f64; 6], Option<[f64; 6]>)>,
    /// For each of `COMBINATIONS`, with the contrast rule and then with every match's own square, with
    /// independent records and then with the stayers as blocks: the separable sum, the split, single
    /// and contrast first terms, the pair term, the estimate, the fallback and the stayers' squares.
    combined: Vec<[f64; 8]>,
    /// With controls, for each target with the kernel of the joint estimate in the pair term, with the contrast
    /// rule and then with every match's own square, with independent records and then with the stayers as
    /// blocks, and the flags in place: the separable sum, the contrast first term, the pair term and the estimate.
    joint: Vec<[f64; 4]>,
}

/// The further linear combinations of the components in the fixtures: weights on the worker variance, the firm
/// variance and the covariance.
const COMBINATIONS: [Weights; 4] = [
    [1.0, -1.0, 0.0],
    [0.0, 1.0, -2.0],
    [0.5, 2.0, -3.0],
    [0.0, 1.0, 0.0],
];

/// The stayers as blocks, with the flags of the panel with controls in place.
struct BlockDraw {
    residual: Vec<f64>,
    effect: Vec<f64>,
    /// Separable sum of the movers alone, estimate, fallback, sum of the stayers' squares, the
    /// pair sum left out, its part of two stayers' records, the estimate with independent records,
    /// and the reported variance with what replaced the movers' part.
    expected: Vec<[f64; 9]>,
    /// As `Draw::leading`, without the loads.
    leading: Vec<[f64; 7]>,
}

fn with_sum(x: [Vec<f64>; 3]) -> [Vec<f64>; 4] {
    let sum = (0..x[0].len())
        .map(|u| x[0][u] + x[1][u] + 2.0 * x[2][u])
        .collect();
    let [a, b, c] = x;
    [a, b, c, sum]
}

fn slices(x: &[Vec<f64>; 4]) -> [&[f64]; 4] {
    [&x[0], &x[1], &x[2], &x[3]]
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
        let pairs = usize::from(name == "controls") * m * (m + 1) / 2;
        let joint = lines
            .by_ref()
            .take(pairs)
            .map(|x| x.try_into().unwrap())
            .collect();
        let ratios: Vec<Vec<f64>> = lines.by_ref().take(n).collect();
        let directions = if name == "controls" { 0 } else { 4 };
        let direction = (0..directions)
            .map(|_| {
                (
                    lines.next().unwrap()[0],
                    lines.next().unwrap(),
                    lines.next().unwrap(),
                )
            })
            .collect();
        let mut draws = Vec::new();
        while let Some(outcome) = lines.next() {
            let left_out = lines.next().unwrap();
            let load = with_sum([0; 3].map(|_| lines.next().unwrap()));
            let within = with_sum([0; 3].map(|_| lines.next().unwrap()));
            let mut leading = Vec::new();
            let expected = [0; 4].map(|_| {
                let row = lines.next().unwrap().try_into().unwrap();
                if directions > 0 {
                    let load = lines.next().unwrap();
                    leading.push((load, lines.next().unwrap().try_into().unwrap()));
                }
                row
            });
            let flagged = (name == "controls").then(|| {
                let flags = lines.next().unwrap().iter().map(|&x| x > 0.5).collect();
                let bound = with_sum([0; 3].map(|_| lines.next().unwrap()));
                let rows = [0; 4].map(|_| lines.next().unwrap().try_into().unwrap());
                (flags, bound, rows)
            });
            let mut blocks = BlockDraw {
                residual: lines.next().unwrap(),
                effect: lines.next().unwrap(),
                expected: Vec::new(),
                leading: Vec::new(),
            };
            for _ in 0..4 {
                blocks
                    .expected
                    .push(lines.next().unwrap().try_into().unwrap());
                if directions > 0 {
                    blocks
                        .leading
                        .push(lines.next().unwrap().try_into().unwrap());
                }
            }
            let mut single = Vec::new();
            for _ in 0..4 {
                let mut row = || lines.next().unwrap().try_into().unwrap();
                single.push((row(), (directions > 0).then(&mut row)));
            }
            let combined = (0..4 * COMBINATIONS.len())
                .map(|_| lines.next().unwrap().try_into().unwrap())
                .collect();
            let joint = (0..pairs.min(16))
                .map(|_| lines.next().unwrap().try_into().unwrap())
                .collect();
            draws.push(Draw {
                joint,
                outcome,
                left_out,
                load,
                within,
                expected,
                leading,
                flagged,
                blocks,
                single,
                combined,
            });
        }
        Self {
            worker: units.iter().map(|x| x[0] as u32).collect(),
            firm: units.iter().map(|x| x[1] as u32).collect(),
            mass: units.iter().map(|x| x[2]).collect(),
            varies: units.iter().map(|x| x[3] > 0.5).collect(),
            movers: m,
            workers,
            firms,
            records: records as f64,
            rows,
            entry,
            joint,
            maker_inverse: ratios.iter().map(|x| x[3]).collect(),
            ratio: with_sum([0, 1, 2].map(|k| ratios.iter().map(|x| x[k]).collect())),
            direction,
            draws,
        }
    }

    fn units(&self) -> PanelUnits<'_> {
        PanelUnits {
            worker: &self.worker,
            firm: &self.firm,
            mass: &self.mass,
            outcome: &[],
            movers: self.movers,
            workers: self.workers,
            firms: self.firms,
        }
    }

    fn place(&self, u: usize, v: usize) -> usize {
        let (u, v) = (u.min(v), u.max(v));
        u * (2 * self.movers - u + 1) / 2 + v - u
    }

    fn exact(&self, u: usize, v: usize) -> [f64; 4] {
        self.entry[self.place(u, v)]
    }

    /// Entries of B that give the kernel of the joint estimate with the two-way ratios.
    fn exact_joint(&self, u: usize, v: usize) -> [f64; 5] {
        let ([p, ..], [w, f, c, on_contrasts]) = (self.exact(u, v), self.joint[self.place(u, v)]);
        let share = if u == v { p - 1.0 } else { p };
        let two_way = |t: usize| 0.5 * share * (self.ratio[t][u] + self.ratio[t][v]);
        let firm = two_way(1);
        [
            p,
            w - two_way(0),
            f - firm,
            c - two_way(2),
            on_contrasts - firm,
        ]
    }
}

fn close(a: f64, b: f64, scale: f64) -> bool {
    (a - b).abs() <= 1e-8 * scale
}

#[test]
fn exact_entries_reproduce_the_dense_reference() {
    for name in ["dense", "medium", "sparse", "controls", "pairs"] {
        let x = Fixture::read(name);
        let none = vec![false; x.mass.len()];
        let network = Network::new(x.units()).unwrap();
        let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
        certify_paths(&network.graph, &paths).unwrap();
        let options = PanelOptions {
            pairs: usize::MAX >> 1,
            alternatives: false,
            reroute: false,
            ..PanelOptions::default()
        };
        let mut panel = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
        panel.set_exact(|u, v| x.exact(u, v));
        for draw in &x.draws {
            // With controls also with units flagged: their parts are 4 F^2 and they have no pairs.
            let cases = std::iter::once((&none, &draw.within, &draw.expected)).chain(
                draw.flagged
                    .as_ref()
                    .map(|(flags, bound, rows)| (flags, bound, rows)),
            );
            for (flagged, bound, expected) in cases {
                let out = panel
                    .evaluate(
                        PanelOutcome {
                            outcome: &draw.outcome,
                            load: slices(&draw.load),
                            ratio: slices(&x.ratio),
                            left_out: &draw.left_out,
                            maker_inverse: &x.maker_inverse,
                            records: x.records,
                            controls: (name == "controls").then(|| ControlOutcome {
                                within: slices(&draw.within),
                                varies: &x.varies,
                                flagged,
                                bound: slices(bound),
                                own_square: None,
                                left_out: None,
                            }),
                            blocks: None,
                            leading: None,
                        },
                        [0, 1, 2, 3].map(|t| expected[t][0]),
                    )
                    .unwrap();
                for (t, (got, want)) in out.iter().zip(expected).enumerate() {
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
}

/// The stayers as blocks against the dense reference: the estimate and its bound, the sum of the
/// stayers' squares, the pairs of two stayers' records in the pair sum left out, the estimate with
/// independent records that the lead shares rest on, and the covariance of the leading score with the
/// remainder. The panel with controls has flagged units of every kind. And the reported variances:
/// one draw has a movers' part of the covariance's estimate that is not positive while the
/// estimate is, for the stayers' squares.
#[test]
fn stayers_as_blocks_reproduce_the_dense_reference() {
    // Estimates that are positive for the stayers' squares alone, by target.
    let mut replaced = [0; 4];
    for name in ["dense", "medium", "sparse", "controls", "pairs"] {
        let x = Fixture::read(name);
        let none = vec![false; x.mass.len()];
        let network = Network::new(x.units()).unwrap();
        let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
        let options = PanelOptions {
            pairs: usize::MAX >> 1,
            alternatives: false,
            reroute: false,
            ..PanelOptions::default()
        };
        let mut panel = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
        panel.set_exact(|u, v| x.exact(u, v));
        for draw in &x.draws {
            let block = &draw.blocks;
            let deviation = panel
                .stayer_deviations(&block.residual, &block.effect)
                .unwrap();
            let (flagged, bound, records) = match &draw.flagged {
                Some((flags, bound, rows)) => (flags, bound, rows),
                None => (&none, &draw.within, &draw.expected),
            };
            let mut input = PanelOutcome {
                outcome: &draw.outcome,
                load: slices(&draw.load),
                ratio: slices(&x.ratio),
                left_out: &draw.left_out,
                maker_inverse: &x.maker_inverse,
                records: x.records,
                controls: (name == "controls").then(|| ControlOutcome {
                    within: slices(&draw.within),
                    varies: &x.varies,
                    flagged,
                    bound: slices(bound),
                    own_square: None,
                    left_out: None,
                }),
                blocks: None,
                leading: None,
            };
            let mut product = panel.leave_out_products(&draw.outcome);
            for a in &mut product {
                for (a, _) in a.iter_mut().zip(flagged).filter(|x| *x.1) {
                    *a = 0.0;
                }
            }
            let own = panel.stayer_pairs(&input, &product);
            input.blocks = Some(StayerBlocks {
                deviation: &deviation,
                pairs: [0, 1, 2, 3].map(|t| block.expected[t][4]),
                centered: false,
                controls: None,
            });
            let separable = [0, 1, 2, 3].map(|t| block.expected[t][0]);
            let out = panel.evaluate(input, separable).unwrap();
            // Where the movers' part is not positive it is replaced on its own.
            let report = panel.report(input, separable, [0.0; 4]).unwrap();
            for (t, want) in block.expected.iter().enumerate() {
                let label = format!("{name} target {t}: {:?} {want:?}", report.terms[t]);
                assert_eq!(f64::from(report.replaced[t]), want[8], "{label}");
                let (got, terms) = (report.covariance[5 * t], &report.terms[t]);
                assert!(close(got, want[7], want[2]), "{label}");
                assert!(got >= terms.stayers, "{label}");
                assert!(want[8] == 0.0 || got >= terms.first(), "{label}");
                replaced[t] += usize::from(report.replaced[t] > 0 && want[1] > 0.0);
            }
            for (t, (got, want)) in out.iter().zip(&block.expected).enumerate() {
                let scale = want[1].abs() + want[2].abs();
                let first = records[t][1] + records[t][2] + records[t][3];
                for (k, (a, b)) in [
                    (got.variance, want[1]),
                    (got.fallback, want[2]),
                    (got.stayers, want[3]),
                    (own[t], want[5]),
                    (got.records[0], want[6]),
                    (got.records[0], records[t][5]),
                    (got.records[1], first),
                    (got.records[2], records[t][6]),
                    (got.first() - got.pair, got.variance),
                ]
                .into_iter()
                .enumerate()
                {
                    assert!(
                        close(a, b, scale),
                        "{name} target {t} term {k}: {a} against {b}"
                    );
                }
                assert!(
                    close(own[t], want[5], want[5].abs() + 1e-6 * scale),
                    "{name} target {t}"
                );
            }
            if block.leading.is_empty() {
                continue;
            }
            let mode = [0, 1, 2, 3].map(|t| x.direction[t].1.as_slice());
            let out = panel
                .leading_covariance(
                    PanelOutcome {
                        load: [0, 1, 2, 3].map(|t| draw.leading[t].0.as_slice()),
                        ratio: [0, 1, 2, 3].map(|t| x.direction[t].2.as_slice()),
                        leading: Some(Leading {
                            value: [0, 1, 2, 3].map(|t| x.direction[t].0),
                            mode,
                            between: None,
                            weight: mode,
                            within: None,
                            bound: None,
                        }),
                        ..input
                    },
                    [0, 1, 2, 3].map(|t| block.leading[t][0]),
                )
                .unwrap();
            for (t, (got, want)) in out.iter().zip(&block.leading).enumerate() {
                let scale = [want[4].sqrt(), want[6].sqrt()];
                for (k, (i, j)) in [(0, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                    for (got, want) in [(got.estimate[k], want[1 + k]), (got.bound[k], want[4 + k])]
                    {
                        assert!(
                            close(got, want, scale[i] * scale[j]),
                            "{name} target {t} entry {k}: {got} against {want}"
                        );
                    }
                }
            }
        }
    }
    assert!(replaced[2] > 0, "{replaced:?}");
}

/// The sensitivity diagnostics against the dense reference, for at least 3 and at least 30 donors, with the
/// stayers as blocks and with independent records: the donors, the averages by length, the variances
/// with what stands for them and the point estimates with their ranges. The panel with controls has
/// flagged units and the forms of its own kernel. The rule for two matches and the number of threads
/// change no bit.
#[test]
fn sensitivity_diagnostics_reproduce_the_dense_reference() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/split_panel/sensitivity.txt"
    );
    let text = std::fs::read_to_string(path).unwrap();
    let mut lines = text.lines().map(|l| -> Vec<f64> {
        let numbers = l.split(' ').filter(|x| !x.is_empty());
        numbers.map(|x| x.parse().unwrap()).collect()
    });
    let mut next = || lines.next().unwrap();
    let mut seen = [0; 5];
    for name in ["dense", "medium", "sparse", "controls", "pairs"] {
        let x = Fixture::read(name);
        let none = vec![false; x.mass.len()];
        let plan = |(two_match_squares, threads): (bool, usize)| {
            let network = Network::new(x.units()).unwrap();
            let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
            let options = PanelOptions {
                pairs: usize::MAX >> 1,
                alternatives: false,
                reroute: false,
                two_match_squares,
                threads,
                ..PanelOptions::default()
            };
            let mut panel =
                SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
            panel.set_exact(|u, v| x.exact(u, v));
            panel
        };
        let panels = [(false, 1), (true, 4)].map(plan);
        for draw in &x.draws {
            let (squares, point, forms) = (next(), next(), [next(), next()]);
            let deviation = panels[0]
                .stayer_deviations(&draw.blocks.residual, &draw.blocks.effect)
                .unwrap();
            let (flagged, bound, records) = match &draw.flagged {
                Some((flags, bound, rows)) => (flags, bound, rows),
                None => (&none, &draw.within, &draw.expected),
            };
            for least in [3, 30] {
                let (averages, lengths) = (next(), next());
                let variance: Vec<Vec<f64>> = (0..8).map(|_| next()).collect();
                let points: Vec<Vec<f64>> = (0..4).map(|_| next()).collect();
                for blocks in [true, false] {
                    let input = PanelOutcome {
                        outcome: &draw.outcome,
                        load: slices(&draw.load),
                        ratio: slices(&x.ratio),
                        left_out: &draw.left_out,
                        maker_inverse: &x.maker_inverse,
                        records: x.records,
                        controls: (name == "controls").then(|| ControlOutcome {
                            within: slices(&draw.within),
                            varies: &x.varies,
                            flagged,
                            bound: slices(bound),
                            own_square: None,
                            left_out: None,
                        }),
                        blocks: blocks.then(|| StayerBlocks {
                            deviation: &deviation,
                            pairs: [0, 1, 2, 3].map(|t| draw.blocks.expected[t][4]),
                            centered: false,
                            controls: None,
                        }),
                        leading: None,
                    };
                    let separable = [0, 1, 2, 3].map(|t| {
                        if blocks {
                            draw.blocks.expected[t][0]
                        } else {
                            records[t][0]
                        }
                    });
                    let of = |panel: &SplitPanel, given: bool| {
                        let report = panel.report(input, separable, [0.0; 4]).unwrap();
                        let more = SensitivityInput {
                            point: [point[0], point[1]],
                            within: &squares,
                            forms: if given {
                                StayerForms::Given([&forms[0], &forms[1]])
                            } else {
                                StayerForms::TwoWay
                            },
                            least,
                        };
                        (panel.sensitivity(input, &report, more).unwrap(), report)
                    };
                    let (found, report) = of(&panels[0], name == "controls");
                    assert_eq!(found, of(&panels[1], name == "controls").0);
                    let label = format!("{name} least {least} blocks {blocks}: {found:?}");
                    let same = |a: f64, b: f64, scale: f64| {
                        assert!(close(a, b, scale), "{a} against {b}, {label}");
                    };
                    assert_eq!(found.donors as f64, averages[0], "{label}");
                    same(found.unit_variance, averages[1], averages[1].abs());
                    same(found.record_variance, averages[2], averages[2].abs());
                    let stayers = found.lengths.iter().filter(|x| x.stayers > 0);
                    if !lengths.is_empty() {
                        assert_eq!(stayers.clone().count(), lengths.len() / 4);
                    }
                    for (got, want) in stayers.zip(lengths.chunks(4)) {
                        let got_counts = [got.records, got.donors, got.source].map(|x| x as f64);
                        assert_eq!(got_counts[..], want[..3], "{label}");
                        same(got.variance, want[3], averages[1]);
                    }
                    for t in 0..4 {
                        let want = &variance[4 * usize::from(!blocks) + t];
                        let got = &found.variance[t];
                        same(got.variance, want[0], report.terms[t].fallback);
                        let codes = [got.status as u32, u32::from(got.replaced)].map(f64::from);
                        assert_eq!(codes[..], want[1..], "{label}");
                        seen[got.status as usize] += 1;
                    }
                    let every = found.by_length.iter().chain(&found.by_record);
                    for (got, want) in every.zip(&points) {
                        same(got.estimate, want[0], 1e-2);
                        same(got.range[0], want[1], 1e-2);
                        same(got.range[1], want[2], 1e-2);
                        assert_eq!(f64::from(got.status as u32), want[3], "{label}");
                        seen[got.status as usize] += 1;
                    }
                }
            }
        }
    }
    assert!(lines.next().is_none());
    // Numbers, averages and first terms that are not positive, and ranges alone.
    assert!([0, 2, 3, 4].iter().all(|&k| seen[k] > 0), "{seen:?}");
}

/// Without controls the forms of the stayers follow from the variance of their records, and values that
/// cannot be formed carry the reason.
#[test]
fn sensitivity_diagnostics_say_why_a_number_is_missing() {
    let x = Fixture::read("medium");
    let network = Network::new(x.units()).unwrap();
    let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
    let options = PanelOptions {
        pairs: usize::MAX >> 1,
        ..PanelOptions::default()
    };
    let mut panel = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
    panel.set_exact(|u, v| x.exact(u, v));
    let draw = &x.draws[0];
    let input = PanelOutcome {
        outcome: &draw.outcome,
        load: slices(&draw.load),
        ratio: slices(&x.ratio),
        left_out: &draw.left_out,
        maker_inverse: &x.maker_inverse,
        records: x.records,
        controls: None,
        blocks: None,
        leading: None,
    };
    let mut report = panel.report(input, [0.0; 4], [0.0; 4]).unwrap();
    let within = vec![0.0; x.movers];
    let run = |report: &PanelReport, forms, least| {
        let more = SensitivityInput {
            point: [0.1, 0.2],
            within: &within,
            forms,
            least,
        };
        panel.sensitivity(input, report, more)
    };
    let status = |x: &Sensitivity| (x.variance[0].status, x.by_length[0].status);
    let missing = run(&report, StayerForms::Missing, 3).unwrap();
    assert_eq!(missing.by_record[1].status, SensitivityStatus::NoKernel);
    assert_eq!(missing.by_record[1].estimate, 0.0);
    let few = run(&report, StayerForms::TwoWay, 1_000).unwrap();
    let want = SensitivityStatus::FewDonors;
    assert_eq!(status(&few), (want, want));
    assert!(few.donors > 0 && few.lengths.iter().all(|x| x.variance == 0.0));
    // A pair sum that takes all of the first term, and a first term that is not positive.
    let given = run(&report, StayerForms::TwoWay, 3).unwrap();
    for (movers, pair, status) in [
        (report.terms[3].movers, 1.0, SensitivityStatus::Given),
        (-1.0, 1.0, SensitivityStatus::NoFirstTerm),
    ] {
        (report.terms[3].movers, report.terms[3].pair) = (movers, pair);
        let found = run(&report, StayerForms::TwoWay, 3).unwrap();
        assert_eq!(found.variance[3].status, status);
        assert_eq!(
            found.variance[3].replaced,
            status == SensitivityStatus::Given
        );
        assert_eq!(found.variance[3].variance > 0.0, movers > 0.0);
        assert_eq!(found.variance[0], given.variance[0]);
        assert_eq!(found.by_record, given.by_record);
    }
    let short = [0.0];
    assert!(run(&report, StayerForms::Given([&short, &short]), 3).is_err());
    // With the stayers as blocks the pair term is the movers', and what they add does not hide a movers'
    // part that is not positive. A pair term just below the whole first term, which is below the
    // movers' part and more.
    report.terms[3] = panel.report(input, [0.0; 4], [0.0; 4]).unwrap().terms[3];
    let of = |report: &PanelReport, input: PanelOutcome<'_>| {
        let more = SensitivityInput {
            point: [0.1, 0.2],
            within: &within,
            forms: StayerForms::TwoWay,
            least: 3,
        };
        panel.sensitivity(input, report, more).unwrap().variance[3]
    };
    report.terms[3].pair = 0.0;
    let first = of(&report, input).variance;
    report.terms[3].pair = first * (1.0 - 1e-6);
    let deviation = vec![0.0; x.mass.len()];
    let blocks = PanelOutcome {
        blocks: Some(StayerBlocks {
            deviation: &deviation,
            pairs: [0.0; 4],
            centered: false,
            controls: None,
        }),
        ..input
    };
    let (records, movers) = (of(&report, input), of(&report, blocks));
    assert!(!records.replaced && (records.variance / first / 1e-6 - 1.0).abs() < 1e-6);
    assert!(movers.replaced && movers.variance == first);
    // What a projected ratio leaves on the diagonal of the kernel is taken out of a stayer's load.
    report.terms[3].pair = 0.0;
    let (mut ratio, mut load) = (x.ratio.clone(), draw.load.clone());
    let mut size = vec![0.0; x.workers];
    for u in x.movers..x.mass.len() {
        size[x.worker[u] as usize] += 1.0;
    }
    for t in 0..4 {
        for u in x.movers..x.mass.len() {
            let noise = ratio[t][u] * [0.3, -0.2, 0.1][u % 3];
            ratio[t][u] += noise;
            load[t][u] -= (1.0 - 1.0 / size[x.worker[u] as usize]) * noise * draw.outcome[u];
        }
    }
    let projected = PanelOutcome {
        load: slices(&load),
        ratio: slices(&ratio),
        ..input
    };
    let gap = of(&report, projected).variance / first - 1.0;
    assert!(gap.abs() < 1e-12, "{gap:e}");
}

/// Every match of a two-match worker, and each of two independent records of a stayer, with its own
/// square, or the larger of the two where their loads have one sign and no control varies within them,
/// against the dense reference, with independent records of the stayers and with the stayers as
/// blocks: the contrast first term, the estimate, the fallback and the covariance of the leading
/// score with the remainder. The pair term is that of the contrast rule bit for bit, and the
/// numbers behind the lead shares are those of the contrast rule with independent records. Nearly
/// every mover of the panel "pairs" has two matches; the panel with controls has flagged units.
#[test]
fn single_matches_reproduce_the_dense_reference() {
    for name in ["dense", "medium", "sparse", "controls", "pairs"] {
        let x = Fixture::read(name);
        let none = vec![false; x.mass.len()];
        let plan = |two_match_squares: bool| {
            let network = Network::new(x.units()).unwrap();
            let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
            let options = PanelOptions {
                pairs: usize::MAX >> 1,
                alternatives: false,
                reroute: false,
                two_match_squares,
                ..PanelOptions::default()
            };
            let mut panel =
                SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
            panel.set_exact(|u, v| x.exact(u, v));
            panel
        };
        let [contrast, squares] = [false, true].map(plan);
        for (draw, blocks) in x.draws.iter().flat_map(|x| [(x, false), (x, true)]) {
            let deviation = squares
                .stayer_deviations(&draw.blocks.residual, &draw.blocks.effect)
                .unwrap();
            let (flagged, bound, records) = match &draw.flagged {
                Some((flags, bound, rows)) => (flags, bound, rows),
                None => (&none, &draw.within, &draw.expected),
            };
            let input = PanelOutcome {
                outcome: &draw.outcome,
                load: slices(&draw.load),
                ratio: slices(&x.ratio),
                left_out: &draw.left_out,
                maker_inverse: &x.maker_inverse,
                records: x.records,
                controls: (name == "controls").then(|| ControlOutcome {
                    within: slices(&draw.within),
                    varies: &x.varies,
                    flagged,
                    bound: slices(bound),
                    own_square: None,
                    left_out: None,
                }),
                blocks: blocks.then(|| StayerBlocks {
                    deviation: &deviation,
                    pairs: [0, 1, 2, 3].map(|t| draw.blocks.expected[t][4]),
                    centered: false,
                    controls: None,
                }),
                leading: None,
            };
            let separable = [0, 1, 2, 3].map(|t| {
                if blocks {
                    draw.blocks.expected[t][0]
                } else {
                    records[t][0]
                }
            });
            let first = if blocks { 3 } else { 0 };
            let out = squares.evaluate(input, separable).unwrap();
            let other = contrast.evaluate(input, separable).unwrap();
            for t in 0..4 {
                let (got, other, want) = (&out[t], &other[t], &draw.single[t].0[first..]);
                let scale = want[0].abs() + want[1].abs() + want[2].abs();
                let pairs = [
                    (got.first_contrast, want[0]),
                    (got.variance, want[1]),
                    (got.fallback, want[2]),
                    (got.first() - got.pair, got.variance),
                    (got.records[0], records[t][5]),
                    (got.records[1], other.records[1]),
                    (got.records[2], other.records[2]),
                ];
                for (k, (a, b)) in pairs.into_iter().enumerate() {
                    assert!(
                        close(a, b, scale),
                        "{name} blocks {blocks} target {t} term {k}: {a} against {b}"
                    );
                }
                assert_eq!(got.pair.to_bits(), other.pair.to_bits());
                // The firm variance and the covariance keep the contrast rule; the kernel of the
                // other two joins the two matches, and their numbers move.
                if t == 1 || t == 2 {
                    assert_eq!(got.variance.to_bits(), other.variance.to_bits());
                } else {
                    assert!((got.variance - other.variance).abs() > 1e-3 * scale);
                }
            }
            if name == "controls" {
                continue;
            }
            let mode = [0, 1, 2, 3].map(|t| x.direction[t].1.as_slice());
            let remainder = PanelOutcome {
                load: [0, 1, 2, 3].map(|t| draw.leading[t].0.as_slice()),
                ratio: [0, 1, 2, 3].map(|t| x.direction[t].2.as_slice()),
                leading: Some(Leading {
                    value: [0, 1, 2, 3].map(|t| x.direction[t].0),
                    mode,
                    between: None,
                    weight: mode,
                    within: None,
                    bound: None,
                }),
                ..input
            };
            let separable = [0, 1, 2, 3].map(|t| {
                if blocks {
                    draw.blocks.leading[t][0]
                } else {
                    draw.leading[t].1[0]
                }
            });
            let out = squares.leading_covariance(remainder, separable).unwrap();
            let other = contrast.leading_covariance(remainder, separable).unwrap();
            for t in 0..4 {
                let want = &draw.single[t].1.unwrap()[first..];
                let scale = [other[t].bound[0].sqrt(), other[t].bound[2].sqrt()];
                for (k, (i, j)) in [(0, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                    let scale = scale[i] * scale[j];
                    // The bound has these squares under either rule.
                    for (got, want) in [
                        (out[t].estimate[k], want[k]),
                        (out[t].bound[k], other[t].bound[k]),
                    ] {
                        assert!(
                            close(got, want, scale),
                            "{name} blocks {blocks} target {t} entry {k}: {got} against {want}"
                        );
                    }
                }
            }
        }
    }
}

/// The kernel of the joint estimate in the pair term and in the corrections of the first term, against the dense
/// reference, with either rule for two matches and for the stayers, and with flagged units. The numbers are not
/// those with the two-way kernel.
#[test]
fn the_kernel_of_the_joint_estimate_reproduces_the_dense_reference() {
    let x = Fixture::read("controls");
    for squares in [false, true] {
        let network = Network::new(x.units()).unwrap();
        let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
        let options = PanelOptions {
            pairs: usize::MAX >> 1,
            alternatives: false,
            reroute: false,
            two_match_squares: squares,
            ..PanelOptions::default()
        };
        let mut panel = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
        panel.set_exact_kernel(|u, v| x.exact_joint(u, v));
        for (draw, blocks) in x.draws.iter().flat_map(|x| [(x, false), (x, true)]) {
            let deviation = panel
                .stayer_deviations(&draw.blocks.residual, &draw.blocks.effect)
                .unwrap();
            let (flagged, bound, _) = draw.flagged.as_ref().unwrap();
            let input = PanelOutcome {
                outcome: &draw.outcome,
                load: slices(&draw.load),
                ratio: slices(&x.ratio),
                left_out: &draw.left_out,
                maker_inverse: &x.maker_inverse,
                records: x.records,
                controls: Some(ControlOutcome {
                    within: slices(&draw.within),
                    varies: &x.varies,
                    flagged,
                    bound: slices(bound),
                    own_square: None,
                    left_out: None,
                }),
                blocks: blocks.then(|| StayerBlocks {
                    deviation: &deviation,
                    pairs: [0.0; 4],
                    centered: false,
                    controls: None,
                }),
                leading: None,
            };
            let place = |t: usize| 4 * t + 2 * usize::from(squares) + usize::from(blocks);
            let want = [0, 1, 2, 3].map(|t| draw.joint[place(t)]);
            let found = panel.evaluate(input, want.map(|x| x[0])).unwrap();
            for (t, (got, want)) in found.iter().zip(&want).enumerate() {
                let scale = got.fallback.abs() + want[2].abs();
                for (a, b) in [
                    (got.first_contrast, want[1]),
                    (got.pair, want[2]),
                    (got.variance, want[3]),
                ] {
                    assert!(
                        close(a, b, scale),
                        "{squares} {blocks} target {t}: {a} against {b}"
                    );
                }
                let two_way = draw.single[t].0[usize::from(blocks) * 3 + 1];
                assert!(!squares || (want[3] - two_way).abs() > 1e-6 * scale);
            }
        }
    }
}

/// Further linear combinations of the components against the dense reference, which takes the
/// combination of the kernels as a kernel like any other: every term, with either rule for two
/// matches, independent records of the stayers and the stayers as blocks, and with flagged units on the
/// panel with controls. A combination without the worker variance has no entry between the two matches
/// of a worker, and keeps the contrast rule, which has no condition on the errors; with it the
/// rule matters.
#[test]
fn combinations_reproduce_the_dense_reference() {
    for name in ["dense", "medium", "sparse", "controls", "pairs"] {
        let x = Fixture::read(name);
        let ratio = combined(&x.ratio);
        let mut variance = Vec::new();
        for squares in [false, true] {
            let network = Network::new(x.units()).unwrap();
            let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
            let options = PanelOptions {
                pairs: usize::MAX >> 1,
                alternatives: false,
                reroute: false,
                two_match_squares: squares,
                ..PanelOptions::default()
            };
            let mut panel =
                SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
            panel.set_exact(|u, v| x.exact(u, v));
            for (draw, blocks) in x.draws.iter().flat_map(|x| [(x, false), (x, true)]) {
                let deviation = panel
                    .stayer_deviations(&draw.blocks.residual, &draw.blocks.effect)
                    .unwrap();
                let none = vec![false; x.mass.len()];
                let (flagged, bound) = match &draw.flagged {
                    Some((flags, bound, _)) => (flags, bound),
                    None => (&none, &draw.within),
                };
                let [load, within, bound] = [&draw.load, &draw.within, bound].map(combined);
                let input = PanelOutcome {
                    outcome: &draw.outcome,
                    load: slices(&load),
                    ratio: slices(&ratio),
                    left_out: &draw.left_out,
                    maker_inverse: &x.maker_inverse,
                    records: x.records,
                    controls: (name == "controls").then(|| ControlOutcome {
                        within: slices(&within),
                        varies: &x.varies,
                        flagged,
                        bound: slices(&bound),
                        own_square: None,
                        left_out: None,
                    }),
                    blocks: blocks.then(|| StayerBlocks {
                        deviation: &deviation,
                        pairs: [0.0; 4],
                        centered: false,
                        controls: None,
                    }),
                    leading: None,
                };
                let place = |k: usize| 4 * k + 2 * usize::from(squares) + usize::from(blocks);
                let want = [0, 1, 2, 3].map(|k| draw.combined[place(k)]);
                let separable = want.map(|x| x[0]);
                let found = panel
                    .combined(COMBINATIONS, input, separable, [0.0; 4])
                    .unwrap();
                for (k, (got, want)) in found.terms.iter().zip(&want).enumerate() {
                    let scale: f64 = want[1..5].iter().map(|x| x.abs()).sum::<f64>() + want[7];
                    let terms = [
                        got.first_split,
                        got.first_single,
                        got.first_contrast,
                        got.pair,
                        got.variance,
                        got.fallback,
                        got.stayers,
                    ];
                    for (term, (a, b)) in terms.into_iter().zip(&want[1..]).enumerate() {
                        assert!(
                            close(a, *b, scale),
                            "{name} {squares} {blocks} {k} term {term}: {a} against {b}"
                        );
                    }
                    variance.push((got.variance, scale));
                }
                // The same input is refused with weights that are no numbers.
                let mut weights = COMBINATIONS;
                weights[2][1] = f64::NAN;
                let refused = panel.combined(weights, input, separable, [0.0; 4]);
                assert_eq!(refused.unwrap_err().code, ErrorCode::InvalidInput);
            }
        }
        let (contrast, squares) = variance.split_at(variance.len() / 2);
        for (k, (a, b)) in contrast.iter().zip(squares).enumerate() {
            if COMBINATIONS[k % 4][0] == 0.0 {
                assert_eq!(a.0.to_bits(), b.0.to_bits(), "{name} {k}");
            } else {
                assert!((a.0 - b.0).abs() > 1e-4 * a.1, "{name} {k}: {a:?} {b:?}");
            }
        }
    }
}

/// Three choices of the prediction sets, those of the dense reference, against its average: for every
/// component and for further combinations the estimate, its first term, the bound on every unit, what is
/// reported and what replaced it, and the spread over the choices; and the averaged covariance of the
/// leading score with the remainder. Each choice has its own products, pairs and, on the panel with
/// controls, flags. The replacement is made once, on the averages: the draw of "sparse" with a movers' part
/// that is not positive is among them.
#[test]
fn several_choices_reproduce_the_average_of_the_dense_reference() {
    const CHOICES: usize = 3;
    let path = format!(
        "{}/tests/fixtures/split_panel/choices.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).unwrap();
    let mut lines = text.lines().map(|line| -> Vec<f64> {
        let numbers = line.split(' ').filter(|x| !x.is_empty());
        numbers.map(|x| x.parse().unwrap()).collect()
    });
    let mut replaced = 0;
    for name in ["medium", "sparse", "controls"] {
        let x = Fixture::read(name);
        let network = Network::new(x.units()).unwrap();
        let edges = network.edges();
        let mut paths = vec![SplitPaths::from_weighted_rows(x.rows.clone(), edges).unwrap()];
        let mut flags = Vec::new();
        for _ in 1..CHOICES {
            let mut row = || -> Vec<(u32, f64)> {
                let x = lines.next().unwrap();
                assert_eq!(x.len(), 1 + 2 * x[0] as usize);
                x[1..].chunks(2).map(|z| (z[0] as u32, z[1])).collect()
            };
            let rows = (0..edges).map(|_| [row(), row()]).collect();
            paths.push(SplitPaths::from_weighted_rows(rows, edges).unwrap());
            certify_paths(&network.graph, paths.last().unwrap()).unwrap();
            if name == "controls" {
                let row = lines.next().unwrap();
                flags.push(row.iter().map(|&x| x > 0.5).collect::<Vec<bool>>());
            }
        }
        assert!(paths[1..].iter().all(|x| x.edges != paths[0].edges));
        let options = PanelOptions {
            pairs: usize::MAX >> 1,
            alternatives: false,
            reroute: false,
            two_match_squares: true,
            ..PanelOptions::default()
        };
        let mut panel = SplitPanel::with_choices(x.units(), network, paths, options).unwrap();
        assert_eq!(panel.choices(), CHOICES);
        panel.set_exact(|u, v| x.exact(u, v));
        panel.set_choice_controls(flags.iter().map(|flagged| OwnControls {
            flagged: flagged.clone(),
            own_square: None,
        }));
        let ratio = combined(&x.ratio);
        let none = vec![false; x.mass.len()];
        for draw in &x.draws {
            let deviation = panel
                .stayer_deviations(&draw.blocks.residual, &draw.blocks.effect)
                .unwrap();
            let flagged = draw.flagged.as_ref().map_or(&none, |x| &x.0);
            // The numbers F of all units, whichever choice flags them.
            let bound: [Vec<f64>; 4] = core::array::from_fn(|t| {
                (0..x.mass.len())
                    .map(|u| draw.load[t][u] * draw.left_out[u] + draw.within[t][u])
                    .collect()
            });
            let [load, within, bound_of] = [&draw.load, &draw.within, &bound].map(combined);
            let input = |k: bool| PanelOutcome {
                outcome: &draw.outcome,
                load: slices(if k { &load } else { &draw.load }),
                ratio: slices(if k { &ratio } else { &x.ratio }),
                left_out: &draw.left_out,
                maker_inverse: &x.maker_inverse,
                records: x.records,
                controls: (name == "controls").then(|| ControlOutcome {
                    within: slices(if k { &within } else { &draw.within }),
                    varies: &x.varies,
                    flagged,
                    bound: slices(if k { &bound_of } else { &bound }),
                    own_square: None,
                    left_out: None,
                }),
                blocks: Some(StayerBlocks {
                    deviation: &deviation,
                    pairs: [0.0; 4],
                    centered: false,
                    controls: None,
                }),
                leading: None,
            };
            let mean = |x: &[f64]| x[..CHOICES].iter().sum::<f64>() / CHOICES as f64;
            let mut leading = Vec::new();
            let want = [0; 4].map(|_| {
                let row = lines.next().unwrap();
                if name != "controls" {
                    leading.push(lines.next().unwrap());
                }
                row
            });
            let separable = want.each_ref().map(|x| mean(x));
            let by_choice: Vec<[f64; 4]> = (0..CHOICES)
                .map(|k| want.each_ref().map(|x| x[k]))
                .collect();
            let report = panel
                .report_of_choices(input(false), separable, [0.0; 4], &by_choice)
                .unwrap();
            for (t, want) in want.iter().enumerate() {
                let [estimate, first, fallback, reported, code, spread] = want[CHOICES..] else {
                    panic!("a row of choices.txt has {} numbers", want.len())
                };
                let (terms, scale) = (&report.terms[t], first.abs() + fallback.abs());
                for (k, (a, b)) in [
                    (terms.variance, estimate),
                    (terms.first(), first),
                    (terms.fallback, fallback),
                    (report.covariance[5 * t], reported),
                    (report.choice_spread[t], spread),
                ]
                .into_iter()
                .enumerate()
                {
                    assert!(close(a, b, scale), "{name} target {t} term {k}: {a} {b}");
                }
                assert_eq!(f64::from(report.replaced[t]), code, "{name} target {t}");
                replaced += usize::from(code > 0.0);
            }
            if name != "controls" {
                let mode = [0, 1, 2, 3].map(|t| x.direction[t].1.as_slice());
                let input = PanelOutcome {
                    load: [0, 1, 2, 3].map(|t| draw.leading[t].0.as_slice()),
                    ratio: [0, 1, 2, 3].map(|t| x.direction[t].2.as_slice()),
                    leading: Some(Leading {
                        value: [0, 1, 2, 3].map(|t| x.direction[t].0),
                        mode,
                        between: None,
                        weight: mode,
                        within: None,
                        bound: None,
                    }),
                    ..input(false)
                };
                let separable = [0, 1, 2, 3].map(|t| mean(&leading[t]));
                let found = panel.leading_covariance(input, separable).unwrap();
                for (t, (got, want)) in found.iter().zip(&leading).enumerate() {
                    let want = &want[CHOICES..];
                    let scale = [want[3].sqrt(), want[5].sqrt()];
                    for (k, (i, j)) in [(0, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                        for (a, b) in [(got.estimate[k], want[k]), (got.bound[k], want[3 + k])] {
                            assert!(
                                close(a, b, scale[i] * scale[j]),
                                "{name} target {t} entry {k}: {a} {b}"
                            );
                        }
                    }
                }
            }
            let want = [0; 4].map(|_| lines.next().unwrap());
            let separable = want.each_ref().map(|x| mean(x));
            let found = panel
                .combined(COMBINATIONS, input(true), separable, [0.0; 4])
                .unwrap();
            for (k, want) in want.iter().enumerate() {
                let [estimate, fallback, reported, code] = want[CHOICES..] else {
                    panic!("a row of choices.txt has {} numbers", want.len())
                };
                let scale = fallback.abs() + want[0].abs();
                for (a, b) in [
                    (found.terms[k].variance, estimate),
                    (found.terms[k].fallback, fallback),
                    (found.variance[k], reported),
                ] {
                    assert!(close(a, b, scale), "{name} combination {k}: {a} {b}");
                }
                assert_eq!(f64::from(found.replaced[k]), code, "{name} combination {k}");
            }
        }
    }
    assert!(lines.next().is_none() && replaced > 0, "{replaced}");
}

/// The combinations of the fixtures of three vectors, the first of four.
fn combined(x: &[Vec<f64>; 4]) -> [Vec<f64>; 4] {
    COMBINATIONS.map(|weights| {
        (0..x[0].len())
            .map(|u| combine(&weights, [x[0][u], x[1][u], x[2][u]]))
            .collect()
    })
}

/// A projected leave-out ratio leaves an entry C_uu in the kernel of the estimate. Where the entries
/// of a unit are exact it is known, and the unit's square is then that of the literal change of
/// y'Cy when its outcome is replaced by the prediction of the fit without it.
#[test]
fn a_single_match_enters_with_the_literal_change_of_the_estimate() {
    let x = Fixture::read("pairs");
    let (n, m) = (x.mass.len(), x.movers);
    let network = Network::new(x.units()).unwrap();
    let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
    let own: Vec<usize> = network.edge_units[..network.contrasts]
        .iter()
        .flatten()
        .map(|&u| u as usize)
        .collect();
    let options = PanelOptions {
        pairs: usize::MAX >> 1,
        two_match_squares: true,
        ..PanelOptions::default()
    };
    let mut panel = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
    panel.set_exact(|u, v| x.exact(u, v));
    // Ratios away from B_uu / M_uu, as projections leave them.
    let mut rng = Uniform(3);
    let ratio = x
        .ratio
        .each_ref()
        .map(|r| -> Vec<f64> { r.iter().map(|r| r * (0.7 + 0.6 * rng.next())).collect() });
    let y = &x.draws[0].outcome;
    let left_out = &x.draws[0].left_out;
    // The movers' block of the kernel of either target with the worker effect.
    let kernel = |t: usize, u: usize, v: usize| {
        let [p, w, f, c] = x.exact(u, v);
        let b = if t == 0 { w } else { w + f + 2.0 * c };
        let maker = f64::from(u8::from(u == v)) - p;
        b - 0.5 * maker * (ratio[t][u] + ratio[t][v])
    };
    let load = [0, 1, 2, 3].map(|t| -> Vec<f64> {
        let mut load = vec![0.0; n];
        for u in 0..m {
            load[u] = (0..m).map(|v| kernel(t, u, v) * y[v]).sum();
        }
        load
    });
    // Leave-out factors of one: no contrast with one prediction takes its own square.
    let (deviation, maker_inverse) = (vec![0.0; n], vec![1.0; n]);
    let input = PanelOutcome {
        outcome: y,
        load: slices(&load),
        ratio: slices(&ratio),
        left_out,
        maker_inverse: &maker_inverse,
        records: x.records,
        controls: None,
        // The stayers' records have no part here.
        blocks: Some(StayerBlocks {
            deviation: &deviation,
            pairs: [0.0; 4],
            centered: false,
            controls: None,
        }),
        leading: None,
    };
    let out = panel.evaluate(input, [0.0; 4]).unwrap();
    for t in [0, 3] {
        let form = |y: &[f64]| -> f64 {
            (0..m)
                .map(|u| y[u] * (0..m).map(|v| kernel(t, u, v) * y[v]).sum::<f64>())
                .sum()
        };
        let whole = form(y);
        let (mut want, mut hollow) = (0.0, 0.0);
        // Of two changes of opposite sign the larger square alone.
        let kept = |[a, b]: [f64; 2]| {
            let (a, b, one) = (a * a, b * b, a * b < 0.0);
            if one {
                a.max(b)
            } else {
                a + b
            }
        };
        let mut dropped = 0;
        for pair in own.chunks(2) {
            let changes = [0, 1].map(|k| {
                let mut other = y.clone();
                other[pair[k]] -= left_out[pair[k]];
                whole - form(&other)
            });
            dropped += usize::from(changes[0] * changes[1] < 0.0);
            want += kept(changes);
            hollow += kept([0, 1].map(|k| 2.0 * left_out[pair[k]] * load[t][pair[k]]));
        }
        assert!(
            dropped > 5 && dropped < own.len() / 2 - 5,
            "{dropped} pairs"
        );
        let got = out[t].first_contrast;
        assert!((got - want).abs() < 1e-8 * want, "target {t}: {got} {want}");
        assert!((hollow - want).abs() > 1e-4 * want, "target {t}");
    }
}

/// Where a control varies within the matches of a two-match worker the change of the estimate has a part
/// from the records' deviations, whose sign does not follow the loads. Outcomes that move only
/// within the matches, by one load w and independent signs in the two, give the estimate the variance 8 w^2,
/// and both squares are needed for it: with the larger one alone wherever the signs differ the
/// mean would be 6 w^2.
#[test]
fn matches_within_which_a_control_varies_keep_both_squares() {
    let x = Fixture::read("pairs");
    let n = x.mass.len();
    let network = Network::new(x.units()).unwrap();
    let own = network.edge_units[0];
    let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
    let options = PanelOptions {
        two_match_squares: true,
        ..PanelOptions::default()
    };
    let mut panel = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
    panel.set_exact(|u, v| x.exact(u, v));
    let (zero, none) = (vec![0.0; n], vec![false; n]);
    let mean = |varies: &[bool], t: usize| -> f64 {
        let of = |[a, b]: [f64; 2]| {
            let mut within = zero.clone();
            (within[own[0] as usize], within[own[1] as usize]) = (0.3 * a, 0.3 * b);
            let input = PanelOutcome {
                outcome: &zero,
                load: [&zero; 4],
                ratio: slices(&x.ratio),
                left_out: &zero,
                maker_inverse: &x.maker_inverse,
                records: x.records,
                controls: Some(ControlOutcome {
                    within: [&within; 4],
                    varies,
                    flagged: &none,
                    bound: [&zero; 4],
                    own_square: None,
                    left_out: None,
                }),
                blocks: None,
                leading: None,
            };
            panel.evaluate(input, [0.0; 4]).unwrap()[t].variance
        };
        let signs = [[1.0, 1.0], [1.0, -1.0], [-1.0, 1.0], [-1.0, -1.0]];
        signs.map(of).iter().sum::<f64>() / 4.0
    };
    let mut varies = none.clone();
    varies[own[1] as usize] = true;
    for t in [0, 3] {
        let variance = 8.0 * 0.3 * 0.3;
        assert!((mean(&varies, t) / variance - 1.0).abs() < 1e-12);
        assert!((mean(&none, t) / variance - 0.75).abs() < 1e-12);
    }
}

/// Cholesky factor of the leading block of size `m`, for probes with these second moments.
fn factor(value: &dyn Fn(usize, usize) -> f64, m: usize) -> Vec<Vec<f64>> {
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
}

/// With the entries of random probes, every term is close to its exact value, and the terms
/// do not depend on the number of threads.
#[test]
fn projected_entries_approach_the_exact_terms() {
    let x = Fixture::read("medium");
    let n = x.movers;
    // Factors of P and of the worker and firm sides of B.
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
        reroute: false,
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
        panel
            .record_leverage((first, width, probes), |c, u| a[u * width + c])
            .unwrap();
        let z: Vec<f64> = (0..n * width).map(|_| sign()).collect();
        let b = product(&w, &z);
        let z: Vec<f64> = (0..n * width).map(|_| sign()).collect();
        let c = product(&f, &z);
        panel
            .record_target(
                (first, width, probes),
                |k, u| b[u * width + k],
                |k, u| c[u * width + k],
            )
            .unwrap();
    }
    let draw = &x.draws[0];
    let out = panel
        .evaluate(
            PanelOutcome {
                outcome: &draw.outcome,
                load: slices(&draw.load),
                ratio: slices(&x.ratio),
                left_out: &draw.left_out,
                maker_inverse: &x.maker_inverse,
                records: x.records,
                controls: None,
                blocks: None,
                leading: None,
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

/// The panel of a fixture with the entries of `probes` random projections. The worker and firm
/// sides are drawn independently, so only the worker and the firm variance have valid entries.
fn projected(x: &Fixture, factors: &[Vec<Vec<f64>>; 3], probes: usize, seed: u64) -> SplitPanel {
    let n = x.movers;
    let mut state = seed;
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
    let network = Network::new(x.units()).unwrap();
    let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
    let options = PanelOptions {
        pairs: usize::MAX >> 1,
        alternatives: false,
        reroute: false,
        ..PanelOptions::default()
    };
    let mut panel = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
    let [a, b, c] = factors.each_ref().map(|l| -> Vec<f64> {
        let z: Vec<f64> = (0..n * probes).map(|_| sign()).collect();
        (0..n)
            .flat_map(|u| (0..probes).map(move |c| (u, c)))
            .map(|(u, c)| (0..=u).map(|r| l[u][r] * z[c * n + r]).sum())
            .collect()
    });
    panel
        .record_leverage((0, probes, probes), |k, u| a[u * probes + k])
        .unwrap();
    panel
        .record_target(
            (0, probes, probes),
            |k, u| b[u * probes + k],
            |k, u| c[u * probes + k],
        )
        .unwrap();
    panel
}

/// The choices between bounds are made on noisy entries. On average over the projections the
/// estimate must stay close to the one with exact entries.
#[test]
fn projection_noise_leaves_little_bias() {
    let report = std::env::var("SPLIT_BIAS").is_ok();
    let cases: &[(&str, usize, u64)] = if report {
        &[
            ("dense", 200, 200),
            ("medium", 200, 200),
            ("sparse", 200, 200),
            ("dense", 800, 100),
            ("medium", 800, 100),
            ("sparse", 800, 100),
        ]
    } else {
        &[("dense", 200, 60), ("medium", 200, 60)]
    };
    for &(name, probes, seeds) in cases {
        let x = Fixture::read(name);
        let n = x.movers;
        let factors = [0, 1, 2].map(|k| factor(&|i, j| x.exact(i, j)[k], n));
        let draws = &x.draws[..x.draws.len().min(2)];
        let inputs: Vec<_> = draws
            .iter()
            .map(|draw| PanelOutcome {
                outcome: &draw.outcome,
                load: slices(&draw.load),
                ratio: slices(&x.ratio),
                left_out: &draw.left_out,
                maker_inverse: &x.maker_inverse,
                records: x.records,
                controls: None,
                blocks: None,
                leading: None,
            })
            .collect();
        // First term of the contrasts, pair term and variance, relative to the variance.
        let mut sum = vec![[[[0.0_f64; 2]; 3]; 2]; draws.len()];
        for seed in 0..seeds {
            let panel = projected(&x, &factors, probes, 1_000 + 7 * seed);
            for ((input, draw), sum) in inputs.iter().zip(draws).zip(&mut sum) {
                let separable = [0, 1, 2, 3].map(|t| draw.expected[t][0]);
                let out = panel.evaluate(*input, separable).unwrap();
                for t in 0..2 {
                    let value = [out[t].first_contrast, out[t].pair, out[t].variance];
                    for (sum, value) in sum[t].iter_mut().zip(value) {
                        sum[0] += value;
                        sum[1] += value * value;
                    }
                }
            }
        }
        let network = Network::new(x.units()).unwrap();
        let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
        let options = PanelOptions {
            pairs: usize::MAX >> 1,
            alternatives: false,
            reroute: false,
            ..PanelOptions::default()
        };
        let mut exact = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
        exact.set_exact(|u, v| x.exact(u, v));
        for (d, ((input, draw), sum)) in inputs.iter().zip(draws).zip(&sum).enumerate() {
            let separable = [0, 1, 2, 3].map(|t| draw.expected[t][0]);
            let want = exact.evaluate(*input, separable).unwrap();
            for t in 0..2 {
                let want = [want[t].first_contrast, want[t].pair, want[t].variance];
                let count = seeds as f64;
                let bias = [0, 1, 2].map(|k| {
                    let mean = sum[t][k][0] / count;
                    let error = ((sum[t][k][1] / count - mean * mean) / count).sqrt();
                    ((mean - want[k]) / want[2], error / want[2])
                });
                if report {
                    println!("{name} probes {probes} draw {d} target {t}: contrast {:+.3} ({:.3}) pair {:+.3} ({:.3}) variance {:+.3} ({:.3})",
                        bias[0].0, bias[0].1, bias[1].0, bias[1].1, bias[2].0, bias[2].1);
                } else {
                    let (bias, error) = bias[2];
                    assert!(
                        bias > -0.02 - 2.0 * error && bias < 0.08 + 2.0 * error,
                        "{name} draw {d} target {t}: {bias} ({error})"
                    );
                }
            }
        }
    }
}

/// Entries of a few units made exact after a small number of projections.
#[test]
fn exact_units_replace_the_noise_of_the_projections() {
    let x = Fixture::read("dense");
    let n = x.movers;
    let factors = [0, 1, 2].map(|k| factor(&|i, j| x.exact(i, j)[k], n));
    let mut panel = projected(&x, &factors, 200, 11);
    let draw = &x.draws[0];
    let input = PanelOutcome {
        outcome: &draw.outcome,
        load: slices(&draw.load),
        ratio: slices(&x.ratio),
        left_out: &draw.left_out,
        maker_inverse: &x.maker_inverse,
        records: x.records,
        controls: None,
        blocks: None,
        leading: None,
    };
    let separable = [0, 1, 2, 3].map(|t| draw.expected[t][0]);
    let noisy = panel.evaluate(input, separable).unwrap();
    let heavy = panel.heavy_units(input).unwrap();
    assert!(!heavy.is_empty() && heavy.len() <= 32, "{heavy:?}");
    panel.set_exact_units(&heavy, 8, |k, v| x.exact(heavy[k] as usize, v));
    let better = panel.evaluate(input, separable).unwrap();
    let rest: Vec<u32> = (0..n as u32).filter(|u| !heavy.contains(u)).collect();
    panel.set_exact_units(&rest, 8, |k, v| x.exact(rest[k] as usize, v));
    let exact = panel.evaluate(input, separable).unwrap();
    for t in 0..4 {
        assert!(noisy[t].entry_error > better[t].entry_error && better[t].entry_error > 0.0);
        assert!(exact[t].entry_error < 1e-4 * noisy[t].entry_error);
        let scale = draw.expected[t][6].abs().max(draw.expected[t][5].abs());
        let error = (exact[t].variance - draw.expected[t][5]).abs();
        assert!(error < 1e-5 * scale, "target {t}: {error} {scale}");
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
            reroute: false,
            ..PanelOptions::default()
        };
        let mut panel = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
        panel.set_exact(|u, v| x.exact(u, v));
        let draw = &x.draws[0];
        panel
            .evaluate(
                PanelOutcome {
                    outcome: &draw.outcome,
                    load: slices(&draw.load),
                    ratio: slices(&x.ratio),
                    left_out: &draw.left_out,
                    maker_inverse: &x.maker_inverse,
                    records: x.records,
                    controls: None,
                    blocks: None,
                    leading: None,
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

#[test]
fn the_leading_covariance_matches_the_dense_reference() {
    for name in ["dense", "medium", "sparse"] {
        let x = Fixture::read(name);
        let network = Network::new(x.units()).unwrap();
        let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
        let options = PanelOptions {
            pairs: usize::MAX >> 1,
            alternatives: false,
            reroute: false,
            ..PanelOptions::default()
        };
        let mut panel = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
        panel.set_exact(|u, v| x.exact(u, v));
        for draw in &x.draws {
            let input = PanelOutcome {
                outcome: &draw.outcome,
                load: slices(&draw.load),
                ratio: slices(&x.ratio),
                left_out: &draw.left_out,
                maker_inverse: &x.maker_inverse,
                records: x.records,
                controls: None,
                blocks: None,
                leading: None,
            };
            let mode = [0, 1, 2, 3].map(|t| x.direction[t].1.as_slice());
            let out = panel
                .leading_covariance(
                    PanelOutcome {
                        load: [0, 1, 2, 3].map(|t| draw.leading[t].0.as_slice()),
                        ratio: [0, 1, 2, 3].map(|t| x.direction[t].2.as_slice()),
                        leading: Some(Leading {
                            value: [0, 1, 2, 3].map(|t| x.direction[t].0),
                            mode,
                            between: None,
                            weight: mode,
                            within: None,
                            bound: None,
                        }),
                        ..input
                    },
                    [0, 1, 2, 3].map(|t| draw.leading[t].1[0]),
                )
                .unwrap();
            for (t, (got, (_, want))) in out.iter().zip(&draw.leading).enumerate() {
                let scale = [want[4].sqrt(), want[6].sqrt()];
                for (k, (i, j)) in [(0, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                    for (got, want) in [(got.estimate[k], want[1 + k]), (got.bound[k], want[4 + k])]
                    {
                        assert!(
                            close(got, want, scale[i] * scale[j]),
                            "{name} target {t} entry {k}: {got} against {want}"
                        );
                    }
                }
            }
        }
    }
}

/// Uniform numbers in [0, 1).
struct Uniform(u64);

impl Uniform {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }
}

/// Per-unit inputs of one evaluation that the test permutes within each stayer. The leave-out
/// factors and the leading modes are the same on every record of a stayer; the ratios are not
/// where the point estimate projects them.
#[derive(Clone)]
struct Inputs {
    ratio: [Vec<f64>; 4],
    remainder_ratio: [Vec<f64>; 4],
    outcome: Vec<f64>,
    left_out: Vec<f64>,
    load: [Vec<f64>; 4],
    within: [Vec<f64>; 4],
    bound: [Vec<f64>; 4],
    flagged: Vec<bool>,
    remainder: [Vec<f64>; 4],
    weight: [Vec<f64>; 4],
    weight_within: [Vec<f64>; 4],
    weight_bound: [Vec<f64>; 4],
    control: Vec<Vec<f64>>,
    deviations: Vec<f64>,
    residual: Vec<f64>,
}

impl Inputs {
    fn permuted(&self, stayers: &[Vec<usize>], order: &[Vec<usize>]) -> Self {
        let apply = |x: &[f64]| {
            let mut y = x.to_vec();
            for (group, order) in stayers.iter().zip(order) {
                for (k, &u) in group.iter().enumerate() {
                    y[u] = x[group[order[k]]];
                }
            }
            y
        };
        let four = |x: &[Vec<f64>; 4]| [0, 1, 2, 3].map(|t| apply(&x[t]));
        let flags: Vec<f64> = self
            .flagged
            .iter()
            .map(|&x| f64::from(u8::from(x)))
            .collect();
        Self {
            ratio: four(&self.ratio),
            remainder_ratio: four(&self.remainder_ratio),
            outcome: apply(&self.outcome),
            left_out: apply(&self.left_out),
            load: four(&self.load),
            within: four(&self.within),
            bound: four(&self.bound),
            flagged: apply(&flags).iter().map(|&x| x > 0.5).collect(),
            remainder: four(&self.remainder),
            weight: four(&self.weight),
            weight_within: four(&self.weight_within),
            weight_bound: four(&self.weight_bound),
            control: self.control.iter().map(|x| apply(x)).collect(),
            deviations: apply(&self.deviations),
            residual: apply(&self.residual),
        }
    }
}

/// Permuting the records of every stayer, outcomes and every input of a record with them, leaves
/// every number of the pass where it was: the estimate and its terms, with and without controls
/// and products made for pairs, the covariance with a leading score, and the units the controls
/// flag. A stayer's records are interchangeable in the design, so nothing may depend on the
/// order in which they reach the pass.
#[test]
fn the_order_of_a_stayers_records_changes_nothing() {
    let mut rng = Uniform(29);
    for (name, controls) in [("medium", false), ("controls", true)] {
        let mut x = Fixture::read(name);
        // A stayer with seven records besides those of the fixture, of two to six.
        let first = x.mass.len();
        let worker = x.workers as u32;
        for _ in 0..7 {
            x.worker.push(worker);
            x.firm.push(0);
            x.mass.push(1.0);
            x.varies.push(false);
            for t in 0..4 {
                let value = x.ratio[t][first - 1];
                x.ratio[t].push(value);
            }
            x.maker_inverse.push(x.maker_inverse[first - 1]);
        }
        x.workers += 1;
        x.records += 7.0;
        let n = x.mass.len();
        let mut stayers: Vec<Vec<usize>> = Vec::new();
        for u in x.movers..n {
            match stayers.last_mut() {
                Some(group) if x.worker[group[0]] == x.worker[u] => group.push(u),
                _ => stayers.push(vec![u]),
            }
        }
        let sizes: Vec<usize> = stayers.iter().map(Vec::len).collect();
        for size in 2..=7 {
            assert!(
                sizes.contains(&size),
                "{name}: no stayer with {size} records"
            );
        }
        // Leading modes, constant on the records of a stayer.
        let constant = |rng: &mut Uniform| -> Vec<f64> {
            let mut v: Vec<f64> = (0..n).map(|_| rng.next() - 0.5).collect();
            for group in &stayers {
                let value = v[group[0]];
                for &u in group {
                    v[u] = value;
                }
            }
            v
        };
        let mode: [Vec<f64>; 4] = [0; 4].map(|_| constant(&mut rng));
        let value = [0.3, 0.2, -0.1, 0.4];
        let draw = &x.draws[0];
        let mut noise = |base: &[f64], scale: f64| -> Vec<f64> {
            (0..n)
                .map(|u| base.get(u).copied().unwrap_or(0.0) + scale * (rng.next() - 0.5))
                .collect()
        };
        let four =
            |base: &[Vec<f64>; 4], scale: f64, noise: &mut dyn FnMut(&[f64], f64) -> Vec<f64>| {
                [0, 1, 2, 3].map(|t| noise(&base[t], scale))
            };
        let zero: [Vec<f64>; 4] = Default::default();
        let base = Inputs {
            ratio: four(&x.ratio, 1e-3, &mut noise),
            remainder_ratio: four(&zero, 0.1, &mut noise),
            outcome: noise(&draw.outcome, 0.3),
            left_out: noise(&draw.left_out, 0.3),
            load: four(&draw.load, 0.01, &mut noise),
            within: four(&zero, if controls { 0.01 } else { 0.0 }, &mut noise),
            bound: four(&zero, 0.01, &mut noise),
            flagged: Vec::new(),
            remainder: four(&draw.load, 0.01, &mut noise),
            weight: four(&zero, 0.1, &mut noise),
            weight_within: four(&zero, 0.01, &mut noise),
            weight_bound: four(&zero, 0.01, &mut noise),
            control: (0..3).map(|_| noise(&[], 0.2)).collect(),
            deviations: noise(&[], 0.04).iter().map(|x| x + 0.02).collect(),
            residual: noise(&[], 0.5),
        };
        let effect = constant(&mut rng);
        // Flags as the pass sets them: the two records of a stayer with two share theirs.
        let mut flagged: Vec<bool> = (0..n).map(|_| controls && rng.next() < 0.1).collect();
        for group in stayers.iter().filter(|group| group.len() == 2) {
            let either = flagged[group[0]] || flagged[group[1]];
            (flagged[group[0]], flagged[group[1]]) = (either, either);
        }
        let base = Inputs { flagged, ..base };
        for (reroute, blocks, two_match_squares) in [
            (false, false, false),
            (true, false, false),
            (true, false, true),
            (true, true, true),
        ] {
            let network = Network::new(PanelUnits {
                workers: x.workers,
                ..x.units()
            })
            .unwrap();
            let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
            let options = PanelOptions {
                pairs: usize::MAX >> 1,
                reroute,
                two_match_squares,
                ..PanelOptions::default()
            };
            let units = PanelUnits {
                workers: x.workers,
                ..x.units()
            };
            let mut panel = SplitPanel::with_predictions(units, network, paths, options).unwrap();
            panel.set_exact(|u, v| x.exact(u, v));
            let separable = [0, 1, 2, 3].map(|t| draw.expected[t][0]);
            let run = |inputs: &Inputs| {
                let deviation = panel.stayer_deviations(&inputs.residual, &effect).unwrap();
                let input = PanelOutcome {
                    outcome: &inputs.outcome,
                    load: slices(&inputs.load),
                    ratio: slices(&inputs.ratio),
                    left_out: &inputs.left_out,
                    maker_inverse: &x.maker_inverse,
                    records: x.records,
                    controls: controls.then(|| ControlOutcome {
                        within: slices(&inputs.within),
                        varies: &x.varies,
                        flagged: &inputs.flagged,
                        bound: slices(&inputs.bound),
                        own_square: None,
                        left_out: None,
                    }),
                    blocks: blocks.then_some(StayerBlocks {
                        deviation: &deviation,
                        pairs: [0.0; 4],
                        centered: true,
                        controls: None,
                    }),
                    leading: None,
                };
                let terms = panel.evaluate(input, separable).unwrap();
                let leading = panel
                    .leading_covariance(
                        PanelOutcome {
                            load: slices(&inputs.remainder),
                            ratio: slices(&inputs.remainder_ratio),
                            leading: Some(Leading {
                                value,
                                mode: slices(&mode),
                                between: None,
                                weight: slices(&inputs.weight),
                                within: controls.then(|| slices(&inputs.weight_within)),
                                bound: controls.then(|| slices(&inputs.weight_bound)),
                            }),
                            ..input
                        },
                        separable,
                    )
                    .unwrap();
                let flags = panel.control_leverage(&inputs.control, &inputs.deviations, 0.05);
                (terms, leading, flags)
            };
            let (want, want_leading, want_flags) = run(&base);
            // Another orthonormal basis of the controls, the first two turned by 45 degrees,
            // gives the same flags. The largest square taken control by control did not.
            let turned: Vec<Vec<f64>> = [(1.0, 1.0), (1.0, -1.0)]
                .iter()
                .map(|(p, q)| {
                    let half = 0.5_f64.sqrt();
                    let pair = base.control[0].iter().zip(&base.control[1]);
                    pair.map(|(a, b)| half * (p * a + q * b)).collect()
                })
                .chain([base.control[2].clone()])
                .collect();
            for limit in [0.03, 0.05, 0.08, 0.12] {
                assert_eq!(
                    panel.control_leverage(&base.control, &base.deviations, limit),
                    panel.control_leverage(&turned, &base.deviations, limit),
                    "{name}: flags at {limit}"
                );
            }
            for _ in 0..4 {
                let order: Vec<Vec<usize>> = stayers
                    .iter()
                    .map(|group| {
                        let mut order: Vec<usize> = (0..group.len()).collect();
                        for k in (1..order.len()).rev() {
                            order.swap(k, (rng.next() * (k + 1) as f64) as usize);
                        }
                        order
                    })
                    .collect();
                let (got, got_leading, got_flags) = run(&base.permuted(&stayers, &order));
                for t in 0..4 {
                    let (a, b) = (&got[t], &want[t]);
                    let scale = b.first_split.abs()
                        + b.first_single.abs()
                        + b.first_contrast.abs()
                        + b.pair.abs()
                        + b.fallback.abs();
                    let pairs = [
                        (a.variance, b.variance),
                        (a.first_split, b.first_split),
                        (a.first_single, b.first_single),
                        (a.first_contrast, b.first_contrast),
                        (a.pair, b.pair),
                        (a.fallback, b.fallback),
                        (a.stayers, b.stayers),
                        (a.records[0], b.records[0]),
                        (a.sampling_error, b.sampling_error),
                        (a.entry_error, b.entry_error),
                    ];
                    for (k, (a, b)) in pairs.into_iter().enumerate() {
                        assert!(
                            (a - b).abs() <= 1e-11 * scale,
                            "{name} reroute {reroute} target {t} term {k}: {a} against {b}"
                        );
                    }
                    let (a, b) = (&got_leading[t], &want_leading[t]);
                    let scale = b
                        .estimate
                        .iter()
                        .chain(&b.bound)
                        .map(|x| x.abs())
                        .sum::<f64>()
                        + b.first.abs()
                        + b.pair.abs();
                    let pairs = (0..3)
                        .flat_map(|k| [(a.estimate[k], b.estimate[k]), (a.bound[k], b.bound[k])])
                        .chain([(a.first, b.first), (a.pair, b.pair)]);
                    for (k, (a, b)) in pairs.enumerate() {
                        assert!(
                            (a - b).abs() <= 1e-11 * scale,
                            "{name} reroute {reroute} leading target {t} entry {k}: {a} against {b}"
                        );
                    }
                }
                // The flags move with the records.
                let back = Inputs {
                    flagged: want_flags.clone(),
                    ..base.clone()
                }
                .permuted(&stayers, &order);
                assert_eq!(got_flags, back.flagged, "{name}: flags");
            }
        }
    }
}

/// Four two-match workers whose contrasts AB and BC have one prediction, through the two AC
/// workers, and four equiprobable outcomes (`make_panel_fixtures.py`, `one_prediction`). The
/// square for AB was chosen from averages over the AC workers, whose predictions hold AB's own
/// outcome: the mean of the firm-variance estimate was 52.27 against a true variance of 54.63.
/// With the averages over the contrasts that do not use it, the pass takes the leave-out residual
/// and its mean is at least the true variance; it equals the dense reference.
#[test]
fn a_contrast_with_one_prediction_keeps_the_bound() {
    let path = format!(
        "{}/tests/fixtures/split_panel/one_prediction.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).unwrap();
    let mut lines = text.lines().map(|l| {
        l.split(' ')
            .map(|x| x.parse::<f64>().unwrap())
            .collect::<Vec<_>>()
    });
    let head = lines.next().unwrap();
    let (n, workers, firms, records) = (head[0] as usize, head[1], head[2], head[3]);
    let units: Vec<Vec<f64>> = lines.by_ref().take(n).collect();
    let mut matrix = || -> Vec<Vec<f64>> { lines.by_ref().take(n).collect() };
    let (p, b) = (matrix(), matrix());
    let ratio = lines.next().unwrap();
    let maker_inverse = lines.next().unwrap();
    let c: Vec<Vec<f64>> = lines.by_ref().take(n).collect();
    let draws: Vec<Vec<f64>> = lines.by_ref().take(4).collect();
    let reference = lines.next().unwrap();
    let worker: Vec<u32> = units.iter().map(|x| x[0] as u32).collect();
    let firm: Vec<u32> = units.iter().map(|x| x[1] as u32).collect();
    let mass: Vec<f64> = units.iter().map(|x| x[2]).collect();
    let mut panel = SplitPanel::plan(
        PanelUnits {
            worker: &worker,
            firm: &firm,
            mass: &mass,
            outcome: &[],
            movers: n,
            workers: workers as usize,
            firms: firms as usize,
        },
        PanelOptions::default(),
    )
    .unwrap();
    panel.set_exact(|u, v| [p[u][v], b[u][v], b[u][v], b[u][v]]);
    let (mut estimate, mut point, mut square) = (0.0, 0.0, 0.0);
    for (y, want) in draws.iter().zip(&reference) {
        let times = |m: &[Vec<f64>]| -> Vec<f64> {
            m.iter()
                .map(|row| row.iter().zip(y).map(|(a, b)| a * b).sum())
                .collect()
        };
        let load = times(&c);
        let fit = times(&p);
        let left_out: Vec<f64> = (0..n).map(|u| (y[u] - fit[u]) * maker_inverse[u]).collect();
        let [_, products] = panel.leave_out_products(y);
        let mut separable = [0.0; 4];
        for u in 0..n {
            for v in 0..n {
                separable[1] += c[u][v] * c[u][v] * products[u] * products[v];
            }
        }
        let report = panel
            .report(
                PanelOutcome {
                    outcome: y,
                    load: [&load; 4],
                    ratio: [&ratio; 4],
                    left_out: &left_out,
                    maker_inverse: &maker_inverse,
                    records,
                    controls: None,
                    blocks: None,
                    leading: None,
                },
                separable,
                [0.0; 4],
            )
            .unwrap();
        let got = report.terms[1].variance;
        assert!(close(got, *want, want.abs()), "{got} against {want}");
        let value: f64 = (0..n).map(|u| y[u] * load[u]).sum();
        estimate += got / 4.0;
        point += value / 4.0;
        square += value * value / 4.0;
    }
    let truth = square - point * point;
    assert!(estimate >= truth, "{estimate} against {truth}");
}

/// `layers` movers between any two neighbours on a ring of `firms` firms, and the plan of their
/// panel. With one layer the only detour of a move is the rest of the ring.
fn ring(firms: u32, layers: u32, options: PanelOptions) -> Result<SplitPanel> {
    let workers = firms * layers;
    let worker: Vec<u32> = (0..workers).flat_map(|w| [w, w]).collect();
    let firm: Vec<u32> = (0..workers)
        .flat_map(|w| [w % firms, (w + 1) % firms])
        .collect();
    let mass = vec![1.0; worker.len()];
    SplitPanel::plan(
        PanelUnits {
            worker: &worker,
            firm: &firm,
            mass: &mass,
            outcome: &[],
            movers: worker.len(),
            workers: workers as usize,
            firms: firms as usize,
        },
        options,
    )
}

/// The plan is refused when the searches and fits take more steps than allowed, whatever the
/// number of threads, and otherwise it is the plan without a limit. On a ring the long detour is
/// used whole: every one of its moves has weight one, so that the prediction has the mean of the
/// focal value.
#[test]
fn a_plan_beyond_its_steps_is_refused_and_no_path_is_cut() {
    let steps = |steps: u64, threads: usize| PanelOptions {
        predictions: PredictionOptions {
            steps: [steps, 0],
            ..PredictionOptions::default()
        },
        threads,
        ..PanelOptions::default()
    };
    let firms = 150;
    let free = ring(firms, 1, PanelOptions::default()).unwrap();
    let paths = free.predictions();
    let taken = paths.telemetry.total_scanned;
    // One fit of 149 edges for each of the 150 moves, and the visits of the searches.
    assert!((150 * 150_u64.pow(3) / 6..151 * 150_u64.pow(3) / 6).contains(&taken));
    for e in 0..firms as usize {
        assert_eq!(paths.offsets[0][e + 1] - paths.offsets[0][e], 149);
    }
    let one = |w: &f64| (w.abs() - 1.0).abs() < 1e-9;
    assert!(paths.weights[0].iter().all(one));
    certify_paths(&free.network().graph, paths).unwrap();
    for threads in [1, 3] {
        let same = ring(firms, 1, steps(taken, threads)).unwrap();
        assert_eq!(same.predictions().edges, paths.edges);
        assert_eq!(same.predictions().weights, paths.weights);
        assert_eq!(same.predictions().telemetry.total_scanned, taken);
        for limit in [taken - 1, taken / 7] {
            let error = ring(firms, 1, steps(limit, threads)).unwrap_err();
            assert_eq!(error.code, ErrorCode::ResourceLimit);
            assert_eq!(
                error.message,
                format!(
                    "planning the split-sample standard errors takes more than {limit} steps on \
                     this network"
                )
            );
        }
    }

    // With two movers between neighbours the evaluation can search again for every move in a
    // set, and these searches are counted in advance.
    let double = ring(100, 2, PanelOptions::default()).unwrap();
    let paths = double.predictions();
    let first = paths.telemetry.total_scanned;
    let later: u64 = (0..200)
        .map(|e| {
            let size = |s: usize| paths.offsets[s][e + 1] - paths.offsets[s][e];
            assert!(size(1) > 0);
            let largest = size(0).max(size(1)) as u64;
            (size(0) + size(1)) as u64 * ((largest + 1).pow(3) / 6)
        })
        .sum();
    assert!(later > 50 * first);
    assert!(ring(100, 2, steps(first + later, 2)).is_ok());
    for limit in [first, first + later - 1] {
        let error = ring(100, 2, steps(limit, 2)).unwrap_err();
        assert_eq!(error.code, ErrorCode::ResourceLimit);
    }

    // The default: a fit of more than 2,000 matches is never begun.
    let error = ring(2_100, 1, PanelOptions::default()).unwrap_err();
    assert_eq!(error.code, ErrorCode::ResourceLimit);
    assert!(error.message.contains("more than 2000 matches"));
}

/// The outside review's network, smaller: beside a direct link between two firms three detours of 12, 13 and 60
/// moves, with 22 movers on every step but the first of the two short ones, which has one. The sets of the
/// direct move have 40 matches at most, and each short detour's single mover uses it. A prediction that avoids that
/// mover needs the long detour.
fn long_detour(options: PanelOptions) -> Result<SplitPanel> {
    let (mut ends, mut firms) = (vec![[0_u32, 1]], 2_u32);
    for length in [12, 13, 60] {
        let mut from = 0;
        for step in 0..length {
            let to = if step + 1 == length {
                1
            } else {
                firms += 1;
                firms - 1
            };
            let movers = if length < 20 && step == 0 { 1 } else { 22 };
            ends.extend((0..movers).map(|_| [from, to]));
            from = to;
        }
    }
    let worker: Vec<u32> = (0..ends.len() as u32).flat_map(|w| [w, w]).collect();
    let firm: Vec<u32> = ends.concat();
    SplitPanel::plan(
        PanelUnits {
            worker: &worker,
            firm: &firm,
            mass: &vec![1.0; worker.len()],
            outcome: &[],
            movers: worker.len(),
            workers: ends.len(),
            firms: firms as usize,
        },
        options,
    )
}

/// A prediction made for a pair has a limit on its size that follows from the network, and beyond it the pair
/// takes the rule for pairs without one: paths along the detour are not fitted with the default limit of 24, or
/// of the edge's own larger set. The plan counts the fits that the limit allows, and the
/// evaluation the edges that its searches visit. None of it depends on the number of threads.
#[test]
fn predictions_made_for_a_pair_have_a_limit_of_their_own() {
    let options = |rerouted: usize, steps: [u64; 2], threads: usize| PanelOptions {
        predictions: PredictionOptions {
            rerouted,
            steps,
            ..PredictionOptions::default()
        },
        threads,
        ..PanelOptions::default()
    };
    let free = PredictionOptions::default().steps;
    let plan = long_detour(options(24, free, 1)).unwrap();
    let paths = plan.predictions();
    let sets = |e: usize| [0, 1].map(|s| paths.offsets[s][e + 1] - paths.offsets[s][e]);
    let edges = paths.rows();
    assert!((0..edges).all(|e| sets(e).iter().all(|&x| x <= 40)));
    // The steps of the plan: its searches and fits, and one fit of the largest size for every edge of a set.
    let planned = |rerouted: usize| {
        let fits = (0..edges).map(sets).filter(|x| x[1] > 0).map(|[a, b]| {
            let most = rerouted.max(a).max(b) as u64;
            (a + b) as u64 * ((most + 1).pow(3) / 6)
        });
        paths.telemetry.total_scanned + fits.sum::<u64>()
    };
    for rerouted in [24, 83] {
        let steps = planned(rerouted);
        assert!(long_detour(options(rerouted, [steps, 0], 3)).is_ok());
        let error = long_detour(options(rerouted, [steps - 1, 0], 3)).unwrap_err();
        assert_eq!(error.code, ErrorCode::ResourceLimit);
    }
    let mut rng = Uniform(16);
    let units = 2 * edges;
    let mut random = || -> Vec<f64> { (0..units).map(|_| rng.next() - 0.5).collect() };
    let (outcome, load, ratio) = (random(), random(), random());
    let (left_out, maker_inverse) = (random(), vec![2.0; units]);
    let evaluate = |rerouted: usize, steps: [u64; 2], threads: usize| {
        let mut panel = long_detour(options(rerouted, steps, threads)).unwrap();
        panel.set_exact(|u, v| {
            let x = 0.1 * (outcome[u] + outcome[v]);
            [x, 0.5 * x, x * x, -0.3 * x]
        });
        let input = PanelOutcome {
            outcome: &outcome,
            load: [&load; 4],
            ratio: [&ratio; 4],
            left_out: &left_out,
            maker_inverse: &maker_inverse,
            records: units as f64,
            controls: None,
            blocks: None,
            leading: None,
        };
        let terms = panel.evaluate(input, [0.0; 4]);
        terms.map(|x| x.map(|x| [x.first(), x.pair].map(f64::to_bits)))
    };
    let limited = evaluate(24, free, 1).unwrap();
    // The predictions that need the detour have 83 to 144 moves here, found by raising the limit one by one.
    assert_eq!(evaluate(82, free, 1).unwrap(), limited);
    assert_ne!(evaluate(83, free, 1).unwrap(), limited);
    for threads in [3, 8] {
        assert_eq!(evaluate(24, free, threads).unwrap(), limited);
    }
    // The searches count: they fail where the plan alone uses up the steps, whatever the threads.
    let steps = planned(24);
    for threads in [1, 3, 8] {
        let error = evaluate(24, [steps, 0], threads).unwrap_err();
        assert_eq!(error.code, ErrorCode::ResourceLimit);
        assert!(error.message.contains("planning the split-sample"));
        let enough = [steps + 100_000_000, 0];
        assert_eq!(evaluate(24, enough, threads).unwrap(), limited);
    }
}

/// The list of pairs whose kernel entries the projections fill has a limit as well.
#[test]
fn a_list_of_pairs_beyond_its_limit_is_refused() {
    let listed = |listed: u64| PanelOptions {
        listed: [listed, 0],
        ..PanelOptions::default()
    };
    let free = ring(60, 2, PanelOptions::default()).unwrap();
    let pairs = free.listed_pairs() as u64;
    assert!(ring(60, 2, listed(pairs)).is_ok());
    let error = ring(60, 2, listed(pairs - 1)).unwrap_err();
    assert_eq!(error.code, ErrorCode::ResourceLimit);
    assert!(error.message.contains("lists more than"));
}

/// A flagged unit enters with its bound alone. With every unit flagged and no leave-out products
/// in the separable sum, the pair term has nothing left and the estimate is the sum of the bounds,
/// with and without products made for pairs.
#[test]
fn a_flagged_unit_has_no_pair_products() {
    let x = Fixture::read("controls");
    let all = vec![true; x.mass.len()];
    let draw = &x.draws[0];
    for reroute in [false, true] {
        let network = Network::new(x.units()).unwrap();
        let paths = SplitPaths::from_weighted_rows(x.rows.clone(), network.edges()).unwrap();
        let options = PanelOptions {
            pairs: usize::MAX >> 1,
            reroute,
            ..PanelOptions::default()
        };
        let mut panel = SplitPanel::with_predictions(x.units(), network, paths, options).unwrap();
        panel.set_exact(|u, v| x.exact(u, v));
        let out = panel
            .evaluate(
                PanelOutcome {
                    outcome: &draw.outcome,
                    load: slices(&draw.load),
                    ratio: slices(&x.ratio),
                    left_out: &draw.left_out,
                    maker_inverse: &x.maker_inverse,
                    records: x.records,
                    controls: Some(ControlOutcome {
                        within: slices(&draw.within),
                        varies: &x.varies,
                        flagged: &all,
                        bound: slices(&draw.load),
                        own_square: None,
                        left_out: None,
                    }),
                    blocks: None,
                    leading: None,
                },
                [0.0; 4],
            )
            .unwrap();
        for (t, out) in out.iter().enumerate() {
            let bounds: f64 = draw.load[t].iter().map(|f| 4.0 * f * f).sum();
            assert_eq!(out.pair, 0.0, "reroute {reroute} target {t}");
            let first = out.first_split + out.first_single + out.first_contrast;
            assert!((first - bounds).abs() <= 1e-12 * bounds, "target {t}");
            assert!(
                (out.fallback - bounds).abs() <= 1e-12 * bounds,
                "target {t}"
            );
        }
    }
}
