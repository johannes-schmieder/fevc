// SPDX-License-Identifier: MIT

//! The restriction test against the dense reference
//! (`fevc/tools/split_inference/make_restriction_fixtures.py`) and its invariances.

use super::*;

/// A prediction made for the first of two units, with the second.
type Made = (usize, usize, Vec<(u32, f64)>);

struct Fixture {
    worker: Vec<u32>,
    level: Vec<u32>,
    mass: Vec<usize>,
    /// Firm and group, or firm and class, of every unit.
    firm: Vec<u32>,
    code: Vec<u32>,
    contrasts: usize,
    rank: usize,
    hypothesis: Hypothesis,
    /// Of every unit: d and 1 / M_ii, or the block D_gg with controls.
    ratio: Vec<Vec<f64>>,
    inverse: Vec<f64>,
    /// Unit and controls of every record, with controls.
    records: Vec<(usize, Vec<f64>)>,
    width: usize,
    /// P_U and Q / r, or the kernel with controls, for pairs of units.
    entry: Vec<Vec<f64>>,
    edges: Vec<[i64; 2]>,
    rows: Vec<[Vec<(u32, f64)>; 2]>,
    two: Vec<bool>,
    made: Vec<(usize, usize, Vec<Made>)>,
    draws: Vec<Draw>,
}

struct Draw {
    outcome: Vec<f64>,
    load: Vec<f64>,
    left_out: Vec<f64>,
    theta: f64,
    gain: f64,
    /// Rule A, then rule B: first_split first_single first_contrast first_stayer separable
    /// dependence correction pair estimate variance bound replaced.
    terms: [Vec<f64>; 2],
}

impl Fixture {
    fn read(name: &str) -> Self {
        let path = format!(
            "{}/tests/fixtures/restriction/{name}.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(path).unwrap();
        let mut lines = text.lines().map(|line| {
            line.split_whitespace()
                .map(|x| x.parse::<f64>().unwrap())
                .collect::<Vec<f64>>()
        });
        let mut next = move || lines.next();
        let head: Vec<usize> = next().unwrap().iter().map(|&x| x as usize).collect();
        let [n, m, contrasts, _, _, _, rank, total, kind, width] = head[..] else {
            panic!("header")
        };
        let units: Vec<Vec<f64>> = (0..n).map(|_| next().unwrap()).collect();
        let of = |k: usize| units.iter().map(|x| x[k] as u32).collect::<Vec<u32>>();
        let mut out = Self {
            worker: of(0),
            level: of(1),
            mass: units.iter().map(|x| x[3] as usize).collect(),
            firm: of(4),
            code: if kind == 1 { of(2) } else { of(5) },
            contrasts,
            rank,
            hypothesis: if kind == 1 {
                Hypothesis::EqualWithin
            } else {
                Hypothesis::EqualGroups
            },
            ratio: Vec::new(),
            inverse: Vec::new(),
            records: Vec::new(),
            width,
            entry: Vec::new(),
            edges: Vec::new(),
            rows: Vec::new(),
            two: Vec::new(),
            made: Vec::new(),
            draws: Vec::new(),
        };
        if width == 0 {
            for _ in 0..n {
                let x = next().unwrap();
                out.ratio.push(vec![x[0]]);
                out.inverse.push(x[1]);
            }
        } else {
            for _ in 0..total {
                let x = next().unwrap();
                out.records.push((x[0] as usize, x[1..].to_vec()));
            }
            for u in 0..n {
                out.ratio
                    .push((0..out.mass[u]).flat_map(|_| next().unwrap()).collect());
            }
        }
        out.entry = (0..n * (n + 1) / 2).map(|_| next().unwrap()).collect();
        for _ in 0..m {
            let x = next().unwrap();
            out.edges.push([x[0] as i64, x[1] as i64]);
        }
        let row = |x: Vec<f64>| -> Vec<(u32, f64)> {
            x[1..].chunks(2).map(|z| (z[0] as u32, z[1])).collect()
        };
        for _ in 0..m {
            out.rows.push([row(next().unwrap()), row(next().unwrap())]);
        }
        out.two = next().unwrap().iter().map(|&x| x == 1.0).collect();
        let pairs = next().unwrap()[0] as usize;
        for _ in 0..pairs {
            let x = next().unwrap();
            let found = (0..x[2] as usize).map(|_| {
                let y = next().unwrap();
                (y[0] as usize, y[1] as usize, row(next().unwrap()))
            });
            out.made
                .push((x[0] as usize, x[1] as usize, found.collect()));
        }
        while let Some(outcome) = next() {
            if width > 0 {
                next();
            }
            let (load, left_out, stat) = (next().unwrap(), next().unwrap(), next().unwrap());
            out.draws.push(Draw {
                outcome,
                load,
                left_out,
                theta: stat[0],
                gain: stat[1],
                terms: [next().unwrap(), next().unwrap()],
            });
        }
        out
    }

    fn units(&self) -> usize {
        self.worker.len()
    }

    /// Unit of every record.
    fn record_unit(&self) -> Vec<usize> {
        if self.width > 0 {
            return self.records.iter().map(|x| x.0).collect();
        }
        let of = |u: usize| std::iter::repeat_n(u, self.mass[u]);
        (0..self.units()).flat_map(of).collect()
    }

    fn controls(&self) -> Vec<Vec<f64>> {
        (0..self.width)
            .map(|k| self.records.iter().map(|x| x.1[k]).collect())
            .collect()
    }

    /// By record: the scaled unit means spread over the records without controls.
    fn outcome(&self, draw: &Draw) -> Vec<f64> {
        self.records_of(&draw.outcome)
    }

    fn records_of(&self, outcome: &[f64]) -> Vec<f64> {
        if self.width > 0 {
            return outcome.to_vec();
        }
        let of = |&u: &usize| outcome[u] / (self.mass[u] as f64).sqrt();
        self.record_unit().iter().map(of).collect()
    }

    fn paths(&self) -> SplitPaths {
        SplitPaths::from_weighted_rows(self.rows.clone(), self.rows.len()).unwrap()
    }

    /// The test on the records in the order `order`, and the record behind every input row.
    fn test(&self, order: &[usize], options: TestOptions, given: bool) -> RestrictionTest {
        self.test_with(order, options, given.then(|| vec![self.paths()]))
    }

    fn test_with(
        &self,
        order: &[usize],
        options: TestOptions,
        paths: Option<Vec<SplitPaths>>,
    ) -> RestrictionTest {
        let unit = self.record_unit();
        let pick = |x: &[u32]| order.iter().map(|&i| x[unit[i]]).collect::<Vec<u32>>();
        let controls: Vec<Vec<f64>> = self
            .controls()
            .iter()
            .map(|x| order.iter().map(|&i| x[i]).collect())
            .collect();
        let controls: Vec<&[f64]> = controls.iter().map(Vec::as_slice).collect();
        let y = self.outcome(&self.draws[0]);
        let y: Vec<f64> = order.iter().map(|&i| y[i]).collect();
        RestrictionTest::with_predictions(
            TestInput {
                worker: &pick(&self.worker),
                firm: &pick(&self.firm),
                code: &pick(&self.code),
                outcome: &y,
                controls: &controls,
            },
            options,
            paths,
        )
        .unwrap()
    }

    fn options(&self) -> TestOptions {
        TestOptions {
            center: false,
            ..TestOptions::new(self.hypothesis)
        }
    }

    /// The predictions that the reference made for pairs. Where several are as short, the searches can
    /// find others.
    fn reference_predictions(&self) -> std::collections::HashMap<(u32, u32), Vec<(u32, f64)>> {
        let made = self.made.iter().flat_map(|x| &x.2);
        let own = made.filter(|x| !x.2.is_empty());
        own.map(|(p, q, x)| ((*p as u32, *q as u32), x.clone()))
            .collect()
    }

    fn all(&self) -> Vec<usize> {
        (0..self.record_unit().len()).collect()
    }
}

const PLAIN: [&str; 4] = ["groups_two_years", "groups_six_years", "classes", "thin"];
const CONTROLS: [&str; 2] = ["year_dummies", "years_by_group"];

fn close(a: f64, b: f64, scale: f64, what: &str) {
    assert!((a - b).abs() <= 1e-8 * scale, "{what}: {a} against {b}");
}

/// Mover units of the fixture in the order of the sample.
fn movers(fixture: &Fixture, test: &RestrictionTest) -> Vec<usize> {
    let mut count = std::collections::HashMap::new();
    for (u, &w) in fixture.worker.iter().enumerate() {
        let own: &mut Vec<u32> = count.entry(w).or_default();
        if !own.contains(&fixture.level[u]) {
            own.push(fixture.level[u]);
        }
    }
    let out: Vec<usize> = (0..fixture.units())
        .filter(|&u| count[&fixture.worker[u]].len() > 1)
        .collect();
    assert_eq!(out.len(), test.sample.worker.len());
    out
}

#[test]
fn the_sample_the_rank_and_the_network_are_those_of_the_reference() {
    for name in PLAIN.iter().chain(&CONTROLS) {
        let f = Fixture::read(name);
        let test = f.test(&f.all(), f.options(), true);
        assert!(test.keep().iter().all(|&x| x), "{name}");
        assert_eq!(test.rank(), f.rank, "{name}");
        assert_eq!(test.model.network.contrasts, f.contrasts);
        let units = movers(&f, &test);
        for (own, given) in test.model.network.edge_units.iter().zip(&f.edges) {
            let own = own.map(|u| units.get(u as usize).map_or(-1, |&u| u as i64));
            assert_eq!(own, *given, "{name}");
        }
        for (e, &two) in f.two.iter().enumerate() {
            assert_eq!(test.plan.one(e), !two, "{name}");
        }
    }
}

#[test]
fn the_geometry_equals_the_pooled_dense_fits() {
    for name in PLAIN {
        let f = Fixture::read(name);
        let test = f.test(&f.all(), f.options(), true);
        let n = f.units();
        let entry = |i: usize, j: usize| {
            let (i, j) = (i.min(j), i.max(j));
            &f.entry[i * n - i * (i + 1) / 2 + j]
        };
        let edges = &test.model.network.edge_units;
        for (e, units) in edges.iter().enumerate() {
            for &u in units.iter().filter(|&&u| (u as usize) < n) {
                close(test.ratios.ratio[e], f.ratio[u as usize][0], 1.0, name);
            }
            // The leave-out factor of a contrast is that of the unit times a known weight.
            let expected = f.inverse[units[0] as usize] * test.model.part[e][0].powi(2);
            close(test.ratios.inverse[e], expected, 10.0, name);
            for l in 0..edges.len() {
                let [mut p, mut q] = [0.0; 2];
                for (x, &u) in units.iter().enumerate().filter(|x| (*x.1 as usize) < n) {
                    for (y, &v) in edges[l].iter().enumerate().filter(|x| (*x.1 as usize) < n) {
                        let weight = test.model.part[e][x] * test.model.part[l][y];
                        let own = entry(u as usize, v as usize);
                        p += weight * own[0];
                        q += weight * own[1];
                    }
                }
                let found = test.model.entry(e, l).unwrap();
                close(found[0], p, 1.0, "P_U");
                close(found[1], q * f.rank as f64, 1.0, "Q");
            }
        }
    }
}

/// Every term of the reference; the first ones by class, in the order of `Draw::terms`.
fn terms(x: &TestResult) -> [f64; 12] {
    [
        x.first.split,
        x.first.single,
        x.first.contrast,
        x.first.stayers,
        x.separable,
        x.dependence,
        x.pair_correction,
        2.0 * (x.separable + x.dependence + x.pair_correction),
        x.estimate,
        x.variance,
        x.first.bound,
        f64::from(x.replaced),
    ]
}

fn compare_terms(f: &Fixture, name: &str) {
    for (rule, kss_pairs) in [true, false].into_iter().enumerate() {
        let options = TestOptions {
            kss_pairs,
            ..f.options()
        };
        let mut test = f.test(&f.all(), options, true);
        test.plan.made = Some(f.reference_predictions());
        // The fixtures hold the estimate before it is divided by the design ratio.
        test.design = None;
        for draw in &f.draws {
            let found = test.evaluate(&f.outcome(draw)).unwrap();
            let scale = found.first.bound;
            close(found.theta, draw.theta, draw.gain / f.rank as f64, name);
            close(found.gain, draw.gain, draw.gain, name);
            for (k, (x, y)) in terms(&found).iter().zip(&draw.terms[rule]).enumerate() {
                close(*x, *y, scale, &format!("{name}, term {k}, rule {rule}"));
            }
            assert!(found.exact && found.variance_error == 0.0 && found.theta_error == 0.0);
        }
    }
}

/// Three choices of the predictions, those of the reference: every term is the mean of the three, the variance
/// the mean of what each reports with its own replacement, and the design ratio is that of the averaged estimate, which
/// is not that of its first choice.
#[test]
fn the_average_over_choices_equals_the_reference() {
    const CHOICES: usize = 3;
    let path = format!(
        "{}/tests/fixtures/restriction/choices.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).unwrap();
    let mut lines = text.lines().map(|line| -> Vec<f64> {
        let numbers = line.split_whitespace();
        numbers.map(|x| x.parse().unwrap()).collect()
    });
    let row = |x: Vec<f64>| -> Vec<(u32, f64)> {
        assert_eq!(x.len(), 1 + 2 * x[0] as usize);
        x[1..].chunks(2).map(|z| (z[0] as u32, z[1])).collect()
    };
    for name in [
        "groups_six_years",
        "thin",
        "year_dummies",
        "few_movers_per_control",
    ] {
        let f = Fixture::read(name);
        let edges = f.edges.len();
        let (mut paths, mut made) = (vec![f.paths()], vec![f.reference_predictions()]);
        for _ in 1..CHOICES {
            let mut next = || row(lines.next().unwrap());
            let rows = (0..edges).map(|_| [next(), next()]).collect();
            paths.push(SplitPaths::from_weighted_rows(rows, edges).unwrap());
            let mut own = std::collections::HashMap::new();
            for _ in 0..lines.next().unwrap()[0] as usize {
                for _ in 0..lines.next().unwrap()[2] as usize {
                    let pair = lines.next().unwrap();
                    let found = row(lines.next().unwrap());
                    if !found.is_empty() {
                        own.insert((pair[0] as u32, pair[1] as u32), found);
                    }
                }
            }
            made.push(own);
        }
        let build = |kss_pairs: bool| {
            let options = TestOptions {
                kss_pairs,
                ..f.options()
            };
            let mut test = f.test_with(&f.all(), options, Some(paths.clone()));
            assert_eq!(test.further.len(), CHOICES - 1);
            test.plan.made = Some(made[0].clone());
            for (plan, made) in test.further.iter_mut().zip(&made[1..]) {
                plan.made = Some(made.clone());
            }
            // The fixtures hold the estimate before it is divided by the design ratio.
            test.design = None;
            test
        };
        let tests = [true, false].map(build);
        // Every choice alone, for what it reports: the last outcome has choices with a replaced estimate
        // beside others that keep theirs.
        let alone: Vec<RestrictionTest> = (0..CHOICES)
            .map(|k| {
                let mut test = f.test_with(&f.all(), f.options(), Some(vec![paths[k].clone()]));
                (test.plan.made, test.design) = (Some(made[k].clone()), None);
                test
            })
            .collect();
        let third = f.records_of(&lines.next().unwrap());
        let outcomes = f.draws.iter().map(|x| f.outcome(x)).chain([third]);
        for (j, y) in outcomes.enumerate() {
            let single: Vec<TestResult> = alone.iter().map(|x| x.evaluate(&y).unwrap()).collect();
            for (rule, test) in tests.iter().enumerate() {
                let found = test.evaluate(&y).unwrap();
                let want = lines.next().unwrap();
                let scale = found.first.bound;
                for (k, (x, y)) in terms(&found).iter().zip(&want).enumerate() {
                    close(*x, *y, scale, &format!("{name}, term {k}"));
                }
                assert_eq!(found.replaced_sets, want[12] as usize);
                close(found.choice_spread, want[13], scale, "spread");
                assert!(found.choice_spread > 1e-3 * scale && found.choices == CHOICES);
                assert_eq!(found.theta, single[0].theta);
                if let Some(draw) = f.draws.get(j) {
                    close(found.theta, draw.theta, draw.gain / f.rank as f64, name);
                }
                if rule == 1 {
                    let own = single.iter().map(|x| x.variance);
                    close(found.variance, mean(own), scale, "mean of the reports");
                    let sets = single.iter().filter(|x| x.replaced > 0).count();
                    assert_eq!(found.replaced_sets, sets);
                    assert!(j < 2 || (1..CHOICES).contains(&sets), "{name}: {sets}");
                    for x in single.iter().filter(|x| x.replaced == 1) {
                        assert_eq!(x.variance, x.first.total());
                    }
                }
            }
        }
        if name == "few_movers_per_control" {
            let want = lines.next().unwrap()[0];
            let joint = tests[1].joint.as_ref().unwrap();
            let found = tests[1].design_ratio(joint, 0.0, 12_800).unwrap();
            println!("design ratio of the average {found:?}, the reference {want}");
            assert!((found.ratio - want).abs() < 4.0 * found.error && found.error < 0.008);
            assert!((found.ratio - 45.0 / 68.0).abs() > 4.0 * found.error);
        }
    }
    assert!(lines.next().is_none());
}

/// The planner's own choices: more of them change the variance and nothing else, their number and seed are
/// reported, one has no spread, and neither the threads nor the seed of the test change them. With
/// projections the draws of signs are as many for all choices as for one, and the mean over seeds is
/// that of exact entries.
#[test]
fn choices_of_the_planner_are_averaged() {
    let f = Fixture::read("groups_six_years");
    let y = f.outcome(&f.draws[0]);
    let of = |options: TestOptions| {
        let mut x = f.test(&f.all(), options, false).evaluate(&y).unwrap();
        x.solves = 0;
        x
    };
    let with = |count: usize, seed: u64| TestOptions {
        choices: ChoiceOptions {
            count,
            seed,
            exact: false,
        },
        ..f.options()
    };
    let (one, four) = (of(with(1, 1)), of(with(4, 1)));
    assert_eq!(one, of(f.options()));
    assert_eq!((one.choices, one.choice_spread), (1, 0.0));
    assert_eq!((four.choices, four.choice_seed), (4, 1));
    assert!(four.choice_spread > 0.0 && four.variance != one.variance);
    assert!(four.pairs > 3 * one.pairs);
    let common = |x: &TestResult| (x.theta, x.first.stayers, x.units, x.rounding, x.exact);
    assert_eq!(common(&one), common(&four));
    let threads = |threads: usize| TestOptions {
        threads,
        ..with(4, 1)
    };
    assert_eq!(of(threads(1)), four);
    assert_eq!(of(threads(7)), four);
    assert_ne!(of(with(4, 2)).variance, four.variance);
    // Zero is the automatic number: this panel has exact entries.
    assert_eq!(of(with(0, 1)).choices, 8);

    let projected = |count: usize, seed: u64| TestOptions {
        exact: [0, 0],
        seed,
        draws: 32,
        ..with(count, 1)
    };
    let solves = |count: usize| {
        let test = f.test(&f.all(), projected(count, 1), false);
        test.evaluate(&y).unwrap().solves
    };
    assert_eq!(solves(1), solves(4));
    for (count, exact) in [(1, &one), (4, &four)] {
        let runs: Vec<TestResult> = (0..400_u64)
            .into_par_iter()
            .map(|seed| of(projected(count, seed)))
            .collect();
        let of = |x: &dyn Fn(&TestResult) -> f64| {
            let mean = runs.iter().map(x).sum::<f64>() / 400.0;
            let square = runs.iter().map(|r| (x(r) - mean).powi(2)).sum::<f64>() / 399.0;
            [mean, square.sqrt()]
        };
        let [mean, spread] = of(&|x| x.separable);
        let [reported, _] = of(&|x| 0.5 * x.error_parts[0]);
        println!(
            "{count} choices: separable sum {mean} against {}, spread {spread}, reported {reported}",
            exact.separable
        );
        assert!((mean - exact.separable).abs() < 0.05 * exact.separable.abs().max(spread));
        let ([variance, _], [sets, _]) = (of(&|x| x.variance), of(&|x| x.replaced_sets as f64));
        println!(
            "variance {variance} against {}, {sets} choices replaced against {}",
            exact.variance, exact.replaced_sets
        );
        let [estimate, spread] = of(&|x| x.estimate);
        let error = of(&|x| x.variance_error)[0] / spread;
        println!(
            "estimate {estimate} against {}, error {error} of the spread",
            exact.estimate
        );
        assert!((0.6..1.7).contains(&error), "{error}");
        let [choices, _] = of(&|x| x.choice_spread);
        println!(
            "spread over the choices {choices} against {}",
            exact.choice_spread
        );
        assert!((choices - exact.choice_spread).abs() <= 0.25 * exact.choice_spread);
    }
}

#[test]
fn the_statistic_and_both_variances_equal_the_reference() {
    for name in PLAIN {
        compare_terms(&Fixture::read(name), name);
    }
}

#[test]
fn with_controls_in_both_fits_every_term_equals_the_reference() {
    for name in CONTROLS {
        let f = Fixture::read(name);
        compare_terms(&f, name);
        // The correction by blocks, the kernel between units and its blocks of zeros.
        let test = f.test(&f.all(), f.options(), true);
        let joint = test.joint.as_ref().unwrap();
        let Ratios { ratio, inverse, .. } = &test.ratios;
        let blocks = joint.blocks(&test.model, ratio, inverse).unwrap();
        let units = movers(&f, &test);
        for (g, &u) in units.iter().enumerate() {
            let n = f.mass[u];
            for j in 0..n {
                let mut one = vec![0.0; n];
                one[j] = 1.0;
                let from = test.sample.start[g];
                let column = joint.inverse(&blocks[g], from, &one);
                let column = joint.gain(&blocks[g], from, &column);
                // The records of a unit are in the order of their outcomes here, those of the fixture in
                // that of the years, so the sums over a row and a column are compared.
                let position = record_of(&f, u, test.sample.order[from + j]);
                let expected: f64 = (0..n).map(|i| f.ratio[u][i * n + position]).sum();
                let found: f64 = column.iter().sum::<f64>() / f.rank as f64;
                close(found, expected, 1.0, name);
            }
        }
        let (own, low, itself) = &test.kernel;
        let (low, rank) = (low.as_ref().unwrap(), f.rank as f64);
        let n = f.units();
        let entry = |i: usize, j: usize| {
            let (i, j) = (i.min(j), i.max(j));
            f.entry[i * n - i * (i + 1) / 2 + j][0]
        };
        let edges = &test.model.network.edge_units;
        for e in 0..edges.len() {
            for l in 0..edges.len() {
                let mut expected = 0.0;
                for (x, &u) in edges[e].iter().enumerate().filter(|x| *x.1 != u32::MAX) {
                    for (y, &v) in edges[l].iter().enumerate().filter(|x| *x.1 != u32::MAX) {
                        expected += test.model.part[e][x]
                            * test.model.part[l][y]
                            * entry(units[u as usize], units[v as usize]);
                    }
                }
                let [p, q] = test.model.entry(e, l).unwrap();
                let mut found = q / rank + 0.5 * p * (own[e] + own[l]) + low.entry(rank, e, l);
                if e == l {
                    found -= own[e];
                    close(itself[e], expected, 0.1, "an edge with itself");
                }
                close(found, expected, 0.1, name);
            }
        }
    }
}

#[test]
fn the_draws_apply_the_kernel_of_the_pairs() {
    for name in PLAIN.iter().chain(&CONTROLS) {
        let f = Fixture::read(name);
        let test = f.test(&f.all(), f.options(), true);
        let (none, diagonal) = (ExactRows::default(), test.diagonal());
        let kernel = test.on_pairs(&none, &diagonal);
        let v: Vec<f64> = (0..f.edges.len())
            .map(|e| ((e * e + 5) % 17) as f64 - 8.0)
            .collect();
        for (e, found) in test.apply(&kernel, &v).unwrap().into_iter().enumerate() {
            let own = |l: usize| match kernel.exact_entry(e, l) {
                Some(c) if l != e => c * v[l],
                _ => test.kernel.2[e] * v[e],
            };
            close(found, (0..v.len()).map(own).sum(), 1.0, name);
        }
    }
}

/// Position of an input record among those of unit `u`.
fn record_of(f: &Fixture, u: usize, record: usize) -> usize {
    let own = |i: &usize| f.records[*i].0 == u;
    (0..f.records.len())
        .filter(own)
        .position(|i| i == record)
        .unwrap()
}

#[test]
fn the_loads_and_leave_out_residuals_equal_the_reference() {
    for name in PLAIN {
        let f = Fixture::read(name);
        let test = f.test(&f.all(), f.options(), true);
        for draw in &f.draws {
            let value = test.model.edge_values(&draw.outcome);
            let images = test.model.images(&[value.clone()]).unwrap();
            let [p, q] = images[0].clone();
            let residual = value.iter().zip(&p).map(|(z, p)| z - p).collect();
            let geometry = (&test.ratios.ratio[..], &test.ratios.inverse[..]);
            let (_, own) = test.outcome(geometry, &[], &[residual, q, value]).unwrap();
            let load = test.model.edge_values(&draw.load);
            let left = test.model.edge_values(&draw.left_out);
            let size = load.iter().fold(0.0_f64, |a, x| a.max(x.abs()));
            for e in 0..load.len() {
                close(own.load[e], load[e], size, name);
                // Of two matches the first gives the leave-out residual of the contrast.
                let [a, b] = test.model.network.edge_units[e];
                let expected = if (b as usize) < f.units() {
                    draw.left_out[a as usize] * test.model.part[e][0].abs()
                } else {
                    left[e]
                };
                close(own.left_out[e], expected, 1.0, name);
            }
        }
    }
}

#[test]
fn the_order_of_the_records_and_the_threads_do_not_matter() {
    for name in ["groups_six_years", "classes", "year_dummies"] {
        let f = Fixture::read(name);
        let n = f.all().len();
        let mixed: Vec<usize> = (0..n).map(|i| (i * 7 + 3) % n).collect();
        let distinct: std::collections::HashSet<_> = mixed.iter().collect();
        assert_eq!(distinct.len(), n);
        for exact in [[2_000, 10_000], [0, 0]] {
            let options = |threads| TestOptions {
                threads,
                exact,
                ..TestOptions::new(f.hypothesis)
            };
            let y = f.outcome(&f.draws[0]);
            let first = f.test(&f.all(), options(1), false).evaluate(&y).unwrap();
            let again = f.test(&f.all(), options(5), false).evaluate(&y).unwrap();
            assert_eq!(first, again, "{name}");
            let z: Vec<f64> = mixed.iter().map(|&i| y[i]).collect();
            let other = f.test(&mixed, options(3), false).evaluate(&z).unwrap();
            assert_eq!(first, other, "{name}");
        }
    }
}

#[test]
fn a_shift_of_the_outcome_changes_nothing() {
    for name in PLAIN {
        let f = Fixture::read(name);
        let test = f.test(&f.all(), TestOptions::new(f.hypothesis), false);
        let y = f.outcome(&f.draws[0]);
        let first = test.evaluate(&y).unwrap();
        let shifted: Vec<f64> = y.iter().map(|x| x + 100.0).collect();
        let second = test.evaluate(&shifted).unwrap();
        close(first.theta, second.theta, first.gain, name);
        close(first.variance, second.variance, 10.0 * first.variance, name);
    }
}

#[test]
fn projections_are_right_on_average_and_their_error_is_reported() {
    const SEEDS: u64 = 160;
    for name in PLAIN.iter().chain(&CONTROLS) {
        let f = Fixture::read(name);
        let y = f.outcome(&f.draws[1]);
        let exact = f.test(&f.all(), f.options(), true).evaluate(&y).unwrap();
        let found: Vec<TestResult> = (0..SEEDS)
            .into_par_iter()
            .map(|seed| {
                let options = TestOptions {
                    exact: [0, 0],
                    seed,
                    ..f.options()
                };
                f.test(&f.all(), options, true).evaluate(&y).unwrap()
            })
            .collect();
        assert!(found.iter().all(|x| !x.exact));
        let n = SEEDS as f64;
        // The parts of the pair term have no error of their own that would hold all the noise.
        let parts = ["separable sum", "pair correction"];
        let check = |what: &str, truth: f64, of: &dyn Fn(&TestResult) -> [f64; 2]| {
            let mean = found.iter().map(|x| of(x)[0]).sum::<f64>() / n;
            let square: f64 = found.iter().map(|x| (of(x)[0] - mean).powi(2)).sum();
            let spread = (square / (n - 1.0)).sqrt();
            let error = (found.iter().map(|x| of(x)[1].powi(2)).sum::<f64>() / n).sqrt();
            let ratio = error / spread;
            println!("{name} {what}: exact {truth:.4e} mean {mean:.4e} sd {spread:.1e} reported {error:.1e}");
            let distance = (mean - truth).abs() / (spread / n.sqrt());
            assert!(distance < 4.5, "{name} {what}: {distance}");
            let reported = parts.contains(&what) || (0.7..1.8).contains(&ratio);
            assert!(reported, "{name} {what}: {ratio}");
        };
        check("separable sum", exact.separable, &|x| [x.separable, 0.0]);
        check("pair correction", exact.pair_correction, &|x| {
            [x.pair_correction, 0.0]
        });
        check("statistic", exact.theta, &|x| [x.theta, x.theta_error]);
        // The first term where that replaces the estimate in every run, which it does for one panel.
        let replaced = found.iter().filter(|x| x.replaced > 0).count();
        assert!([0, found.len()].contains(&replaced), "{name}: {replaced}");
        check("variance", exact.variance, &|x| {
            [x.variance, x.variance_error]
        });
    }
}

/// Mean over seeds, and its standard error.
fn over_seeds(seeds: u64, of: impl Fn(u64) -> f64 + Sync + Send) -> [f64; 2] {
    let found: Vec<f64> = (0..seeds).into_par_iter().map(of).collect();
    let n = seeds as f64;
    let mean = found.iter().sum::<f64>() / n;
    let square: f64 = found.iter().map(|x| (x - mean).powi(2)).sum();
    [mean, (square / (n * (n - 1.0))).sqrt()]
}

/// Two movers between a hub and each of some firms, all firms in one class.
fn star(leaves: u32, options: TestOptions) -> RestrictionTest {
    let firms: Vec<(u32, u32)> = (0..2 * leaves).map(|w| (0, 1 + w / 2)).collect();
    let (worker, firm) = pairs(&firms);
    let input = TestInput {
        worker: &worker,
        firm: &firm,
        code: &vec![0; worker.len()],
        outcome: &[],
        controls: &[],
    };
    RestrictionTest::new(input, options).unwrap()
}

#[test]
fn projected_ratios_have_little_bias() {
    // Without the jackknife the offset of the statistic below is 0.0047 on average (the reference has
    // the same test).
    let test = star(12, TestOptions::new(Hypothesis::EqualWithin));
    let [mean, error] = over_seeds(3_000, |seed| {
        let found = Ratios::projected(&Projections::new(&test.model, 200, seed).unwrap());
        let sum = |(d, m): (&f64, &f64)| d / m;
        let offset: f64 = found.ratio.iter().zip(&test.ratios.inverse).map(sum).sum();
        offset - 1.0
    });
    assert!(error < 0.0006, "{error}");
    assert!(mean.abs() < 3.5 * error, "{mean} {error}");
}

#[test]
fn projected_pair_terms_have_little_bias() {
    // The sum over all pairs from draws against the same with exact entries and the projected ratios,
    // which are part of the statistic. The entry that they leave for a unit with itself matters on a
    // star, where the row of a unit has one other unit.
    let options = |exact, seed| TestOptions {
        exact,
        seed,
        ..TestOptions::new(Hypothesis::EqualWithin)
    };
    let y: Vec<f64> = (0..480)
        .map(|i| ((i * i * 7 + 3 * i) % 101) as f64 / 50.0 - 1.0)
        .collect();
    let exact = star(120, options([2_000, 10_000], 0));
    let means = joint::unit_sums(&exact.sample, &ordered(&exact.sample, &y, true));
    let value = exact.model.edge_values(&means);
    let a = exact.plan.products(&value, &exact.ratios.inverse).first;
    let [mean, error] = over_seeds(1_500, |seed| {
        let test = star(120, options([0, 0], seed));
        let ratio = &test.ratios.ratio;
        let mut truth = 0.0;
        for e in 0..a.len() {
            for l in (0..a.len()).filter(|&l| l != e) {
                let [p, q] = exact.model.entry(e, l).unwrap();
                let c = q / 120.0 + 0.5 * p * (ratio[e] + ratio[l]);
                truth += c * c * a[e] * a[l];
            }
        }
        test.evaluate(&y).unwrap().separable / truth - 1.0
    });
    println!("separable sum: off by {mean} with the standard error {error}");
    assert!(mean.abs() < 0.0005 && error < 0.0001, "{mean} {error}");

    // The squared entries of the frame, with one factor from each half of the projections.
    let f = Fixture::read("groups_two_years");
    let sum = |options: TestOptions| -> f64 {
        let test = f.test(&f.all(), options, true);
        let (none, diagonal) = (ExactRows::default(), test.diagonal());
        let kernel = test.on_pairs(&none, &diagonal);
        let of = |k: usize| test.plan.coefficient(&kernel, k)[0];
        (0..test.plan.frame.len()).map(of).sum()
    };
    let truth = sum(f.options());
    let [mean, error] = over_seeds(600, |seed| {
        sum(TestOptions {
            exact: [0, 0],
            seed,
            ..f.options()
        }) / truth
            - 1.0
    });
    println!("coefficients: off by {mean} with the standard error {error}");
    assert!(mean.abs() < 0.02, "{mean} {error}");
}

#[test]
fn projected_ratios_keep_the_worker_effects_of_two_matches_out() {
    // With one ratio per match the statistic would move with the level of these workers.
    for name in PLAIN {
        let f = Fixture::read(name);
        let options = TestOptions {
            exact: [0, 0],
            ..f.options()
        };
        let test = f.test(&f.all(), options, true);
        let two: Vec<u32> = (0..f.contrasts)
            .map(|e| f.worker[f.edges[e][0] as usize])
            .collect();
        let y = f.outcome(&f.draws[0]);
        let unit = f.record_unit();
        let shifted: Vec<f64> = y
            .iter()
            .zip(&unit)
            .map(|(y, &u)| {
                let k = two.iter().position(|&w| w == f.worker[u]);
                y + k.map_or(0.0, |k| 100.0 * (k as f64 + 1.0))
            })
            .collect();
        let (a, b) = (test.evaluate(&y).unwrap(), test.evaluate(&shifted).unwrap());
        // The wages are of the order of 1e4 now, so rounding is larger by as much.
        close(a.theta, b.theta, 1e2 * a.gain, name);
        close(a.variance, b.variance, 1e2 * a.first.bound, name);
    }
}

#[test]
fn the_trace_shows_a_wrong_restricted_model() {
    for exact in [[2_000, 10_000], [0, 0]] {
        let f = Fixture::read("groups_two_years");
        let options = TestOptions {
            exact,
            ..f.options()
        };
        let test = f.test(&f.all(), options, true);
        assert!(geometry(&test.model, &options).is_ok());
        // Two firms that the hypothesis keeps apart are one in the restricted fit.
        let mut wrong = test.sample;
        let rank = test.model.rank;
        let last = wrong.restricted_levels as u32 - 1;
        for level in wrong.restricted.iter_mut().filter(|x| **x < 4) {
            *level = last;
        }
        let mut model = Model::new(&wrong, 1e-11, options.exact, options.direct).unwrap();
        assert!(model.rank > rank);
        model.rank = rank;
        let error = geometry(&model, &options).unwrap_err();
        assert_eq!(error.code, ErrorCode::AccountingIdentityFailed, "{error}");
    }
}

type Rows = (Vec<u32>, Vec<u32>);

/// One record in each of the two matches of workers 0, 1, ...
fn pairs(firms: &[(u32, u32)]) -> Rows {
    let worker = (0..firms.len() as u32).flat_map(|w| [w, w]).collect();
    (worker, firms.iter().flat_map(|&(a, b)| [a, b]).collect())
}

fn attempt(
    (worker, firm): &Rows,
    code: &[u32],
    hypothesis: Hypothesis,
    controls: &[&[f64]],
) -> Result<RestrictionTest> {
    RestrictionTest::new(
        TestInput {
            worker,
            firm,
            code,
            outcome: &[],
            controls,
        },
        TestOptions::new(hypothesis),
    )
}

#[test]
fn hypotheses_that_the_sample_cannot_test_are_refused() {
    use Hypothesis::{EqualGroups, EqualWithin};
    let rows = pairs(&[(0, 1), (0, 1), (1, 2), (1, 2), (0, 2), (0, 2)]);
    let by_worker = |x: [u32; 6]| -> Vec<u32> { x.iter().flat_map(|&g| [g, g]).collect() };
    let group = by_worker([0, 1, 0, 1, 0, 1]);
    let refused = |rows: &Rows, code: &[u32], hypothesis, message: &str| {
        let error = attempt(rows, code, hypothesis, &[]).unwrap_err();
        assert!(error.message.contains(message), "{error}");
        error.code
    };
    let alternating: Vec<u32> = (0..12).map(|i| i % 2).collect();
    refused(&rows, &alternating, EqualGroups, "constant within worker");
    refused(&rows, &[0; 12], EqualGroups, "one value only");
    let every: Vec<u32> = (0..12).collect();
    refused(&rows, &every, EqualWithin, "not constant within firm");
    refused(&rows, &rows.1.clone(), EqualWithin, "restricts nothing");
    let one = by_worker([0, 0, 0, 1, 0, 0]);
    let code = refused(&rows, &one, EqualGroups, "group 2 has no movers");
    assert_eq!(code, ErrorCode::GraphEmpty);
    // The two groups share one firm only.
    let firm = |(&f, &g): (&u32, &u32)| if g == 1 && f > 0 { f + 2 } else { f };
    let firms: Vec<u32> = rows.1.iter().zip(&group).map(firm).collect();
    let apart = (rows.0.clone(), firms);
    let code = refused(&apart, &group, EqualGroups, "restricts nothing");
    assert_eq!(code, ErrorCode::SingularInformation);
    let tie = pairs(&[(0, 1), (0, 1), (0, 1), (2, 3), (2, 3), (2, 3)]);
    let code = refused(&tie, &[0; 12], EqualWithin, "tie");
    assert_eq!(code, ErrorCode::GraphUnidentified);
    // What is left: three common firms, two restrictions. Every match has one prediction.
    let test = attempt(&rows, &group, EqualGroups, &[]).unwrap();
    assert_eq!(test.rank(), 2);
    let y: Vec<f64> = (0..12).map(|i| f64::from(i * i % 7)).collect();
    let found = test.evaluate(&y).unwrap();
    assert_eq!(found.units, [6, 6, 6]);
    assert!(found.variance > 0.0);
    assert!(test.evaluate(&y[1..]).is_err());
    assert!(test.evaluate(&[f64::NAN; 12]).is_err());
}

#[test]
fn components_are_ranked_by_firms_and_classes_can_leave_worker_effects_alone() {
    // A triangle against four movers between two other firms.
    let rows = pairs(&[(0, 1), (1, 2), (2, 0), (3, 4), (3, 4), (3, 4), (3, 4)]);
    let test = attempt(&rows, &[0; 14], Hypothesis::EqualWithin, &[]).unwrap();
    assert_eq!((test.rank(), test.sample.firms[0]), (2, 3));
    assert_eq!(test.keep().iter().filter(|&&x| x).count(), 6);
    // One class: every contrast is a loop of the restricted network, whose fit is zero.
    let fit = test.model.fits[1].fit(&[1.0, -2.0, 3.0], &mut None);
    assert_eq!(fit.unwrap(), [0.0; 3]);
}

#[test]
fn iterative_and_direct_fits_agree() {
    for name in PLAIN.iter().chain(&CONTROLS) {
        let f = Fixture::read(name);
        let y = f.outcome(&f.draws[0]);
        let [a, b] = [0, 1_000].map(|direct| {
            let options = TestOptions {
                exact: [0, 0],
                direct,
                ..f.options()
            };
            f.test(&f.all(), options, true).evaluate(&y).unwrap()
        });
        close(a.theta, b.theta, a.gain, name);
        close(a.variance, b.variance, a.first.bound, name);
        close(a.variance_error, b.variance_error, a.first.bound, name);
    }
    // On a network that the preconditioner does not solve by itself.
    let firms: Vec<(u32, u32)> = (0..5_000_u32)
        .map(|w| (w % 1_200, (w * w % 1_187 + 7 * w + 1) % 1_200))
        .filter(|(a, b)| a != b)
        .collect();
    let (worker, firm) = pairs(&firms);
    let code: Vec<u32> = firm.iter().map(|f| f % 40).collect();
    let z: Vec<f64> = (0..worker.len())
        .map(|i| ((i * i + 3) % 101) as f64 - 50.0)
        .collect();
    let [a, b] = [0, 5_000].map(|direct| {
        let options = TestOptions {
            exact: [0, 0],
            direct,
            probes: 4,
            ..TestOptions::new(Hypothesis::EqualWithin)
        };
        let input = TestInput {
            worker: &worker,
            firm: &firm,
            code: &code,
            outcome: &[],
            controls: &[],
        };
        let test = RestrictionTest::new(input, options).unwrap();
        let value = test.model.edge_values(&z[..test.sample.worker.len()]);
        test.model.images(&[value]).unwrap().remove(0)
    });
    for (a, b) in a.iter().flatten().zip(b.iter().flatten()) {
        close(*a, *b, 10.0, "a fit on a larger network");
    }
}

#[test]
fn the_rank_counts_groups_that_overlap_in_pairs() {
    // One firm is common to all three groups, which would give the rank zero.
    let sets: [&[u32]; 3] = [&[0, 1, 2, 4, 5], &[0, 1, 2, 3], &[2, 3, 4, 5, 6]];
    let (mut firms, mut group) = (Vec::new(), Vec::new());
    for (g, own) in sets.iter().enumerate() {
        for _ in 0..2 {
            for (i, &a) in own.iter().enumerate() {
                for &b in &own[i + 1..] {
                    firms.push((a, b));
                    group.extend([g as u32; 2]);
                }
            }
        }
    }
    let test = attempt(&pairs(&firms), &group, Hypothesis::EqualGroups, &[]).unwrap();
    assert_eq!(test.rank(), 14 - 7 - 3 + 1);
    assert_eq!(test.sample.firms, [7, 6, 1]);
}

#[test]
fn a_network_that_takes_too_much_work_is_refused() {
    let f = Fixture::read("groups_six_years");
    let unit = f.record_unit();
    let pick = |x: &[u32]| unit.iter().map(|&u| x[u]).collect::<Vec<u32>>();
    let (worker, firm, code) = (pick(&f.worker), pick(&f.firm), pick(&f.code));
    let input = TestInput {
        worker: &worker,
        firm: &firm,
        code: &code,
        outcome: &[],
        controls: &[],
    };
    let mut options = f.options();
    options.predictions.steps = [100, 0];
    let steps = RestrictionTest::new(input, options).unwrap_err();
    options = f.options();
    options.listed = [10, 0];
    let listed = RestrictionTest::new(input, options).unwrap_err();
    for error in [steps, listed] {
        assert_eq!(error.code, ErrorCode::ResourceLimit);
        let planning = error.message.starts_with("planning the split-sample");
        assert!(planning, "{error}");
    }
}

#[test]
fn the_rank_with_controls_is_that_of_the_joint_fits() {
    let f = Fixture::read("year_dummies");
    let unit = f.record_unit();
    let pick = |x: &[u32]| unit.iter().map(|&u| x[u]).collect::<Vec<u32>>();
    let rows = (pick(&f.worker), pick(&f.firm));
    let code = pick(&f.code);
    let run = |x: &[&[f64]]| attempt(&rows, &code, f.hypothesis, x);
    let plain = run(&[]).unwrap().rank();
    let noise = |k: usize| ((k * 7919) % 1013) as f64 / 1013.0;
    // Constant within firm and group, not within firm: it takes the place of one restriction.
    let level = |&u: &usize| noise(f.level[u] as usize + 1);
    let own: Vec<f64> = unit.iter().map(level).collect();
    assert_eq!(run(&[&own]).unwrap().rank(), plain - 1);
    let mut nearly = own.clone();
    for (i, x) in nearly.iter_mut().enumerate() {
        *x += 1e-4 * noise(i);
    }
    let error = run(&[&nearly]).unwrap_err();
    assert_eq!(error.code, ErrorCode::AmbiguousControlBasis);
    // Redundant and rescaled controls, and constants, change nothing.
    let n = unit.len();
    let columns: Vec<Vec<f64>> = (1..3)
        .map(|j| (0..n).map(|i| noise(i * i + 31 * j * i + j)).collect())
        .collect();
    let (z, w) = (&columns[0], &columns[1]);
    let sum: Vec<f64> = z.iter().zip(w).map(|(a, b)| a + b).collect();
    let scaled: Vec<f64> = z.iter().map(|z| 1e6 * z + 2000.0).collect();
    let one = run(&[z, w]).unwrap();
    let two = run(&[&scaled, w, &sum, &vec![7.0; n]]).unwrap();
    assert_eq!((one.rank(), two.rank()), (plain, plain));
    let y = f.outcome(&f.draws[0]);
    let (one, two) = (one.evaluate(&y).unwrap(), two.evaluate(&y).unwrap());
    close(one.theta, two.theta, one.gain, "statistic");
    close(one.variance, two.variance, one.first.bound, "variance");
    // A dummy for one match of a mover: the other records do not predict it.
    let mover = f.edges[0][0] as usize;
    let own = |&u: &usize| f64::from(u8::from(u == mover));
    let dummy: Vec<f64> = unit.iter().map(own).collect();
    let error = run(&[&dummy]).unwrap_err();
    assert_eq!(error.code, ErrorCode::NonestimableDeletion);
}

/// A hub and `firms` firms, each with `movers` movers from the hub and four stayers with two early and two
/// late records, and a control for early and late at every firm.
fn stayers_design(firms: u32, movers: u32) -> (Rows, Vec<Vec<f64>>) {
    let (mut worker, mut firm) = (Vec::new(), Vec::new());
    let mut late = Vec::new();
    for j in 0..firms {
        for k in 0..movers + 4 {
            let w = j * (movers + 4) + k;
            if k < movers {
                worker.extend([w; 2]);
                firm.extend([0, j + 1]);
                late.extend([(j, 0.0), (j, 1.0)]);
            } else {
                worker.extend([w; 4]);
                firm.extend([j + 1; 4]);
                late.extend([(j, 0.0), (j, 0.0), (j, 1.0), (j, 1.0)]);
            }
        }
    }
    let control = |j: u32| late.iter().map(move |x| if x.0 == j { x.1 } else { 0.0 });
    let controls = (0..firms).map(|j| control(j).collect()).collect();
    ((worker, firm), controls)
}

#[test]
fn dependence_within_a_stayer_does_not_move_the_statistic() {
    // The kernel between any two records of a stayer is zero, so the mean under the hypothesis is zero
    // for any dependence. With a unit for every record the pairs of a phase would give 12 / 11 rho.
    let (rows, controls) = stayers_design(3, 24);
    let controls: Vec<&[f64]> = controls.iter().map(Vec::as_slice).collect();
    let n = rows.0.len();
    let input = TestInput {
        worker: &rows.0,
        firm: &rows.1,
        code: &vec![0; n],
        outcome: &[],
        controls: &controls,
    };
    let options = TestOptions {
        center: false,
        ..TestOptions::new(Hypothesis::EqualWithin)
    };
    let test = RestrictionTest::new(input, options).unwrap();
    assert_eq!((test.rank(), test.sample.stayer.len() - 1), (3, 12));
    let theta = |on: &[usize]| {
        let mut y = vec![0.0; n];
        on.iter().for_each(|&i| y[i] = 1.0);
        test.evaluate(&y).unwrap().theta
    };
    let own: Vec<usize> = (0..n).filter(|&i| rows.0[i] == 24).collect();
    assert_eq!(own.len(), 4);
    for &i in &own {
        assert!(theta(&[i]).abs() < 1e-14);
        for &j in own.iter().filter(|&&j| j > i) {
            assert!(theta(&[i, j]).abs() < 1e-14, "{i} {j}");
        }
    }
    // Between a mover and the stayer it is not.
    assert!((theta(&[own[0], 0]) - theta(&[0])).abs() > 1e-6);

    // The rejection rate under a correlation of 0.8 within early and within late, 41 per cent with a
    // unit for every record.
    let (rows, controls) = stayers_design(20, 24);
    let controls: Vec<&[f64]> = controls.iter().map(Vec::as_slice).collect();
    let code = vec![0; rows.0.len()];
    let test = attempt(&rows, &code, Hypothesis::EqualWithin, &controls).unwrap();
    let rejected: usize = (0..1_000_u64)
        .into_par_iter()
        .map(|seed| {
            let rng = CounterRng::new(seed);
            let normal = |i: usize| {
                let u = |k| {
                    let word = rng.word(ProbeDomain::Diagnostic, i as u64, k, 0) >> 12;
                    (word as f64 + 0.5) / (1_u64 << 52) as f64
                };
                (-2.0 * u(0).ln()).sqrt() * (std::f64::consts::TAU * u(1)).cos()
            };
            let mut y: Vec<f64> = (0..rows.0.len()).map(normal).collect();
            for w in test.sample.stayer.windows(2) {
                for r in [w[0] + 1, w[0] + 3] {
                    let (first, second) = (test.sample.order[r - 1], test.sample.order[r]);
                    y[second] = 0.8 * y[first] + 0.6 * y[second];
                }
            }
            usize::from(test.evaluate(&y).unwrap().z.unwrap() > 1.6449)
        })
        .sum();
    println!("rejected {rejected} of 1,000");
    assert!(rejected < 50, "{rejected}");
}

#[test]
fn a_control_that_rests_on_one_stayer_is_refused() {
    let (rows, _) = stayers_design(3, 24);
    let n = rows.0.len();
    let run = |x: &[f64]| attempt(&rows, &vec![0; n], Hypothesis::EqualWithin, &[x]);
    let mut own = 0.0;
    let mut one: Vec<f64> = rows
        .0
        .iter()
        .map(|&w| {
            own += f64::from(u8::from(w == 24));
            if w == 24 {
                own
            } else {
                0.0
            }
        })
        .collect();
    let error = run(&one).unwrap_err();
    assert_eq!(error.code, ErrorCode::NonestimableDeletion);
    assert!(
        error.message.contains("one worker who never changes firm"),
        "{error}"
    );
    // With some variation of the control elsewhere the worker can be left out.
    (one[0], one[3], one[4]) = (1.0, 0.5, 2.0);
    assert_eq!(run(&one).unwrap().rank(), 3);
}

#[test]
fn projections_do_not_accept_a_deletion_that_the_controls_make_impossible() {
    // Four movers between a hub and each of 2,001 firms. A control for one record cannot be estimated
    // without its match; the projected ratios accepted it with 6 of these 11 seeds. A control for
    // two records or more, each of another mover, can.
    let firms: Vec<(u32, u32)> = (0..8_004).map(|w| (0, 1 + w / 4)).collect();
    let rows = pairs(&firms);
    let n = rows.0.len();
    let run = |records: usize, exact: [usize; 2], seed: u64| {
        let mut control = vec![0.0; n];
        (0..records).for_each(|k| control[10 * k] = 1.0);
        let input = TestInput {
            worker: &rows.0,
            firm: &rows.1,
            code: &vec![0; n],
            outcome: &[],
            controls: &[&control],
        };
        let options = TestOptions {
            seed,
            exact,
            ..TestOptions::new(Hypothesis::EqualWithin)
        };
        RestrictionTest::new(input, options)
    };
    let seeds: Vec<u64> = (1..=10).chain([8_675_309]).collect();
    seeds.par_iter().for_each(|&seed| {
        let error = run(1, [2_000, 10_000], seed).unwrap_err();
        assert_eq!(error.code, ErrorCode::NonestimableDeletion, "{seed}");
        // Of a control for two records each match holds one half, the limit from which it is solved for.
        for (records, most) in [(2, 2), (4, 0), (40, 0)] {
            let test = run(records, [2_000, 10_000], seed).unwrap();
            assert!(!test.model.is_exact());
            assert!(test.exact_ratios <= most, "{records} {seed}");
        }
    });
    // The exact ratios are those of the exact geometry, in the replicates too.
    let (found, exact) = (
        run(2, [0, 0], 1).unwrap(),
        run(2, [3_000, 10_000], 1).unwrap(),
    );
    assert_eq!((found.exact_ratios, exact.exact_ratios), (1, 0));
    let (a, b) = (&found.ratios, &exact.ratios);
    for e in (0..found.model.edges()).filter(|&e| a.variance[e] == 0.0) {
        close(a.ratio[e], b.ratio[e], 1e-3, "ratio");
        close(a.inverse[e], b.inverse[e], 1.0, "left");
        for [ratio, inverse] in &a.without {
            assert_eq!((ratio[e], inverse[e]), (a.ratio[e], a.inverse[e]));
        }
    }
}

#[test]
fn a_deletion_is_refused_where_the_effects_alone_leave_little_of_the_match() {
    // A mover with two matches of 50 records across a ring of 160 firms: without controls the others
    // leave 1 / 668 of the contrast. The control is a dummy for the second match, or has some
    // variation elsewhere.
    let mut firms: Vec<(u32, u32)> = Vec::new();
    for a in 0..160 {
        firms.extend([(a, (a + 1) % 160); 3]);
    }
    let (mut worker, mut firm) = pairs(&firms);
    worker.extend([480; 100]);
    firm.extend([0; 50].iter().chain(&[80; 50]));
    let n = worker.len();
    let code: Vec<u32> = firm.iter().map(|f| f % 8).collect();
    for direct in [0, 1_000] {
        let run = |elsewhere: usize| {
            let mut control: Vec<f64> = (0..n).map(|i| f64::from(u8::from(i >= n - 50))).collect();
            (0..elsewhere).for_each(|k| control[14 * k] = 1.0);
            let input = TestInput {
                worker: &worker,
                firm: &firm,
                code: &code,
                outcome: &[],
                controls: &[&control],
            };
            let options = TestOptions {
                exact: [0, 0],
                direct,
                ..TestOptions::new(Hypothesis::EqualWithin)
            };
            RestrictionTest::new(input, options)
        };
        let error = run(0).unwrap_err();
        assert_eq!(error.code, ErrorCode::NonestimableDeletion, "{direct}");
        assert_eq!(run(3).unwrap().rank(), 159 - 7);
    }
}

/// Two groups on `firms` firms, `copies` movers for every pair of firms and group.
fn complete(firms: u32, copies: usize) -> (Rows, Vec<u32>) {
    let mut moves = Vec::new();
    let mut group = Vec::new();
    for g in 0..2 {
        for a in 0..firms {
            for b in a + 1..firms {
                moves.extend(std::iter::repeat_n((a, b), copies));
                group.extend(std::iter::repeat_n(g, 2 * copies));
            }
        }
    }
    (pairs(&moves), group)
}

fn noise(seed: u64, i: usize) -> f64 {
    let u = |k| {
        let word = CounterRng::new(seed).word(ProbeDomain::Diagnostic, 1, i as u64, k);
        ((word >> 12) as f64 + 0.5) / (1_u64 << 52) as f64
    };
    (-2.0 * u(0).ln()).sqrt() * (std::f64::consts::TAU * u(1)).cos()
}

#[test]
fn rounding_is_not_a_test() {
    // Firm effects that are the same in both groups and a little noise, which the rounding of the wages
    // and of the fits overtakes at 1e-8: 262 of 500 rejections there without the limit.
    let (rows, group) = complete(11, 2);
    let n = rows.0.len();
    // Not the noise of one of the draws, which would then be fitted exactly.
    let controls: Vec<f64> = (0..n).map(|i| noise(1_000, i)).collect();
    let input = |controls| TestInput {
        worker: &rows.0,
        firm: &rows.1,
        code: &group,
        outcome: &[],
        controls,
    };
    let with: [&[f64]; 1] = [&controls];
    for (what, exact, direct, controls) in [
        ("exact", [2_000, 10_000], 1_000, &with[..0]),
        ("projected", [0, 0], 1_000, &with[..0]),
        ("iterative", [0, 0], 0, &with[..0]),
        ("exact with a control", [2_000, 10_000], 1_000, &with[..]),
        ("iterative with a control", [0, 0], 0, &with[..]),
    ] {
        let options = TestOptions {
            exact,
            direct,
            ..TestOptions::new(Hypothesis::EqualGroups)
        };
        let test = RestrictionTest::new(input(controls), options).unwrap();
        for (size, level) in [
            (1.0, 0.0),
            (1e-2, 0.0),
            (1e-3, 0.0),
            (1e-6, 0.0),
            (1e-7, 0.0),
            (1e-8, 0.0),
            (1e-9, 0.0),
            (0.0, 0.0),
            (0.0, 1e8 / 3.0),
        ] {
            let draws = if options.exact[0] > 0 { 300 } else { 30 };
            let found: Vec<TestResult> = (0..draws)
                .into_par_iter()
                .map(|seed| {
                    let own = |i: usize| level + 0.1 * f64::from(rows.1[i]) + size * noise(seed, i);
                    test.evaluate(&(0..n).map(own).collect::<Vec<f64>>())
                        .unwrap()
                })
                .collect();
            let count = |of: &dyn Fn(&TestResult) -> bool| found.iter().filter(|x| of(x)).count();
            let ratio = |x: &TestResult| x.variance.max(0.0).sqrt() / x.rounding;
            let least = found.iter().map(ratio).fold(f64::INFINITY, f64::min);
            // The error of the statistic itself, where the truth is zero.
            let error = found.iter().map(|x| x.theta.abs() / x.rounding);
            let error = error.fold(0.0, f64::max);
            let rejected = count(&|x| x.z.is_some_and(|z| z > 1.6449));
            let withheld = count(&|x| x.withheld.is_some());
            println!(
                "{what} noise {size:e} level {level:e}: se / rounding from {least:.1e}, withheld \
                 {withheld} rejected {rejected} of {draws}; largest statistic / rounding {error:.1e}"
            );
            assert!(found.iter().all(|x| x.z.is_some() == x.withheld.is_none()));
            assert!(rejected as f64 <= 0.05 * draws as f64 + 1.0);
            if size >= 1e-3 {
                assert_eq!(withheld, 0, "{what} {size}");
            } else if size == 0.0 {
                assert_eq!(withheld as u64, draws, "{what}");
                assert!(error <= 10.0, "{what}: {error}");
            }
        }
    }
}

#[test]
fn the_design_ratio_is_that_of_the_reference() {
    // Every direction of the controls rests on four movers, a quarter on each. With the predictions of
    // the reference the exact ratio is 45 / 68 (`RP.design_ratio`).
    let f = Fixture::read("few_movers_per_control");
    compare_terms(&f, "few_movers_per_control");
    for exact in [[2_000, 10_000], [0, 0]] {
        let options = TestOptions {
            exact,
            ..f.options()
        };
        let mut test = f.test(&f.all(), options, true);
        close(test.control_share, 0.25, 1.0, "share");
        let first = test.design.unwrap();
        assert!(first.draws <= 1_024 && first.error < 0.03, "{first:?}");
        test.plan.made = Some(f.reference_predictions());
        let joint = test.joint.as_ref().unwrap();
        let more = test.design_ratio(joint, 0.0, 12_800).unwrap();
        println!("design ratio {first:?}, with more draws {more:?}");
        // With projections the ratio is that of the estimate with their entries.
        let error = if exact[0] > 0 { 4.0 * more.error } else { 0.03 };
        assert!((more.ratio - 45.0 / 68.0).abs() < error, "{more:?}");
        assert!(more.error < 0.008);
        // It divides the variance and all its errors, and does not move with the seed of the test.
        let y = f.outcome(&f.draws[0]);
        let found = test.evaluate(&y).unwrap();
        close(
            found.variance,
            found.unadjusted / first.ratio,
            1.0,
            "variance",
        );
        assert_eq!(found.z, Some(found.theta / found.variance.sqrt()));
        test.design = None;
        let plain = test.evaluate(&y).unwrap();
        assert_eq!(plain.variance, found.unadjusted);
        let scaled = plain.variance_error / first.ratio;
        close(found.variance_error, scaled, 1.0, "error");
        // A ratio within its own noise leaves no test, one above one changes nothing.
        for (ratio, withheld, variance) in [
            (0.05, Some(NoTest::Controls), plain.variance),
            (-0.4, Some(NoTest::Controls), plain.variance),
            (1.3, None, plain.variance),
        ] {
            test.design = Some(DesignRatio { ratio, ..first });
            let found = test.evaluate(&y).unwrap();
            assert_eq!((found.withheld, found.variance), (withheld, variance));
            assert_eq!(found.z.is_none(), withheld.is_some());
        }
    }
    let other = TestOptions {
        seed: 77,
        ..f.options()
    };
    let (one, two) = (
        f.test(&f.all(), f.options(), true),
        f.test(&f.all(), other, true),
    );
    assert_eq!(one.design, two.design);
    // Controls that no worker holds much of have no ratio.
    for name in CONTROLS {
        let f = Fixture::read(name);
        let test = f.test(&f.all(), f.options(), true);
        assert!(test.control_share > 0.0 && test.control_share < 0.1);
        assert!(test.design.is_none(), "{name}");
    }
}

#[test]
fn the_square_of_a_match_with_one_prediction_is_free_of_the_worker_effect() {
    let f = Fixture::read("thin");
    let test = f.test(&f.all(), f.options(), true);
    let (model, plan) = (&test.model, &test.plan);
    let single: Vec<usize> = (plan.edges() - (f.edges.len() - f.contrasts)..plan.edges())
        .filter(|&e| plan.one(e))
        .collect();
    assert_eq!(single.len(), 6);
    let worker = |e: usize| test.sample.worker[model.network.edge_units[e][0] as usize];
    let inverse = &test.ratios.inverse;
    let units = |firm: f64, worker: f64| -> Vec<f64> {
        let level = |x: u32, k: usize| noise(500 + k as u64, x as usize);
        (0..f.units())
            .map(|u| {
                let mean = firm * level(f.level[u], 0) + worker * level(f.worker[u], 1);
                (f.mass[u] as f64).sqrt() * mean + 0.2 * noise(502, u)
            })
            .collect()
    };
    // Without firm effects the deviation from the worker's other matches stands for the error, with
    // large ones the leave-out residual.
    for (firm, chosen) in [(0.0, true), (5.0, false)] {
        let value = model.edge_values(&units(firm, 1.0));
        let own = plan.products(&value, inverse).own;
        let taken = single.iter().filter(|&&e| own[e].is_some()).count();
        assert!([taken == 0, taken > 3][usize::from(chosen)], "{taken}");
        for &e in &single {
            // Another outcome of the match moves its deviation one for one, and never the choice.
            let mut other = value.clone();
            other[e] += 7.0;
            let moved = plan.products(&other, inverse).own[e];
            assert_eq!(moved.is_some(), own[e].is_some());
            if let (Some(a), Some(b)) = (own[e], moved) {
                close(b - a, 7.0, 1.0, "own error");
                let (mut sum, mut mass) = (0.0, 0.0);
                for l in (f.contrasts..plan.edges()).filter(|&l| l != e && worker(l) == worker(e)) {
                    sum += model.root[l] * value[l];
                    mass += model.root[l].powi(2);
                }
                close(a, value[e] - model.root[e] * sum / mass, 1.0, "deviation");
            }
        }
        // The levels of the workers change neither.
        let shifted = model.edge_values(&units(firm, 60.0));
        for (a, b) in own.iter().zip(plan.products(&shifted, inverse).own) {
            assert_eq!(a.is_some(), b.is_some());
            close(a.unwrap_or(0.0), b.unwrap_or(0.0), 10.0, "worker effects");
        }
    }
}

#[test]
fn an_estimate_that_is_not_positive_is_replaced_by_its_first_term() {
    let f = Fixture::read("groups_six_years");
    let test = f.test(&f.all(), f.options(), true);
    let mut replaced = 0;
    for seed in 0..200_u64 {
        let rng = CounterRng::new(seed);
        let y: Vec<f64> = (0..f.all().len())
            .map(|i| {
                let u = (rng.word(ProbeDomain::Diagnostic, 0, i as u64, 0) >> 12) as f64;
                (2.0 * u / (1_u64 << 52) as f64 - 1.0).powi(9)
            })
            .collect();
        let x = test.evaluate(&y).unwrap();
        let expected = match x.replaced {
            0 => x.estimate,
            1 => x.first.total(),
            _ => x.first.bound,
        };
        assert_eq!(x.variance, expected);
        assert_eq!(x.replaced > 0, x.estimate <= 0.0);
        replaced += usize::from(x.replaced == 1);
    }
    assert!(replaced > 5, "{replaced}");
}
