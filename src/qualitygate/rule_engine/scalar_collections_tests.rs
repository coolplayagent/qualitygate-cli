use super::*;

fn item(text: &str, index: usize) -> Item<'static, i64> {
    Item {
        atom: Atom::Text(Text::ReplacedPath(Arc::from(text))),
        origin: Some(index),
    }
}

#[test]
fn evidence_resolves_only_retained_origins_and_checks_the_final_deadline() {
    let mut work = Work::new(&|| false);
    let file = item("src/订单.rs", 7);
    let passed = Value::scalar(Atom::Bool(true), Some(&file));
    let failed = Value::scalar(Atom::Bool(false), Some(&file));
    let calls = std::cell::Cell::new(0);
    let locate = |index| {
        calls.set(calls.get() + 1);
        index
    };
    work.observe(&passed, format_args!("/pass"), Some(&file), &[], locate);
    assert_eq!(calls.get(), 0);
    for index in 0..66 {
        work.observe(&failed, format_args!("/{index}"), Some(&file), &[], locate);
    }
    assert_eq!(calls.get(), 64);
    let result = work
        .finish(false, BTreeMap::from([("entities", 0..8)]))
        .unwrap();
    assert_eq!(result.entities, 8);
    assert_eq!(result.false_observations[63].current, Some(7));
    assert_eq!(result.false_observations[63].expression_path, "/63");
    assert_eq!(result.omitted_observations, 2);

    let expired = Work::<usize>::new(&|| true);
    assert!(
        expired
            .finish(true, BTreeMap::new())
            .unwrap_err()
            .to_string()
            .contains("deadline")
    );
}

#[test]
fn borrowed_and_computed_text_compare_by_content_and_only_paths_have_previews() {
    let source = String::from("src/订单.rs");
    let mut work = Work::<usize>::new(&|| false);
    let items: Vec<Item<'_, i64>> = [
        Text::Input(&source),
        Text::Computed(Arc::from(source.as_str())),
        Text::Path(&source),
        Text::ReplacedPath(Arc::from(source.as_str())),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, text)| Item {
        atom: Atom::Text(text),
        origin: Some(index),
    })
    .collect();
    for left in &items {
        for right in &items {
            assert!(work.compare(left, Relation::Eq, right).unwrap());
        }
    }
    assert_eq!(work.scanned_bytes, 32 * source.len());
    let distinct = work.distinct(items.clone()).unwrap();
    assert_eq!(distinct.len(), 1);
    assert_eq!(distinct[0].origin, Some(0));
    for entry in items {
        let replaced = work
            .replace(entry, "src/", "tests/", Replacement::Prefix)
            .unwrap()
            .item()
            .unwrap();
        work.missing(&replaced, "/expression", &|i| i);
    }
    let samples = work.missing_items.unwrap().samples;
    assert_eq!(samples.len(), 4);
    for (index, sample) in samples.iter().enumerate() {
        assert_eq!(sample.origin, Some(index));
        assert_eq!(
            sample.expected_path.as_deref(),
            (index >= 2).then_some("tests/订单.rs")
        );
    }
}

#[test]
fn literal_operations_preserve_utf8_boundaries_and_only_change_the_requested_end() {
    use Replacement::*;
    for (mode, input, from, to, expected) in [
        (
            Prefix,
            "src/源码/src/例.rs",
            "src/",
            "tests/",
            "tests/源码/src/例.rs",
        ),
        (Prefix, "a/src/file.rs", "src/", "tests/", "a/src/file.rs"),
        (Suffix, "a.rs.rs", ".rs", "_test.rs", "a.rs_test.rs"),
        (Suffix, "a.rs.tmp", ".rs", "_test.rs", "a.rs.tmp"),
        (All, "a.rs.rs", ".rs", "_test.rs", "a_test.rs_test.rs"),
        (Prefix, "模块/模块", "模块/", "", "模块"),
        (Suffix, "模块/模块", "/模块", "", "模块"),
        (Prefix, "", "x", "y", ""),
        (Suffix, "abc", "abc", "", ""),
        (Suffix, "e\u{301}", "é", "x", "e\u{301}"),
    ] {
        let mut work = Work::<usize>::new(&|| false);
        let entry = work
            .replace(item(input, 9), from, to, mode)
            .unwrap()
            .item()
            .unwrap();
        assert_eq!(entry.origin, Some(9));
        assert!(
            matches!(entry.atom, Atom::Text(value) if value.is_path() && value.as_str() == expected)
        );
        assert!(work.scanned_bytes >= from.len() + input.len());
    }
    let mut work = Work::<usize>::new(&|| false);
    assert!(work.replace(item("a", 1), "", "b", Prefix).is_err());
    work.scanned_bytes = MAX_SCAN_BYTES;
    assert!(work.replace(item("a", 1), "a", "b", Prefix).is_err());
    let mut work = Work::<usize>::new(&|| false);
    work.materialized_bytes = MAX_FACT_BYTES - 1;
    assert!(work.replace(item("x", 1), "x", "yy", Suffix).is_err());
}

#[test]
fn missing_previews_are_bounded_and_do_not_echo_general_strings() {
    let mut work = Work::<usize>::new(&|| false);
    let path = "长".repeat(1025);
    let left = vec![
        item(&path, 1),
        Item {
            atom: Atom::Text(Text::Input("private text")),
            origin: Some(2),
        },
    ];
    let pass = work
        .set_operation(left, &[], SetOperation::Subset, None, "/expression", |i| i)
        .unwrap()
        .boolean()
        .unwrap();
    assert!(!pass);
    let missing = work.missing_items.unwrap();
    assert_eq!(
        missing.samples[0].expected_path.as_deref(),
        Some("长".repeat(1024).as_str())
    );
    assert!(missing.samples[0].path_truncated);
    assert!(missing.samples[1].expected_path.is_none());
    assert_eq!(missing.samples[1].origin, Some(2));
    assert!(
        !serde_json::to_string(&missing)
            .unwrap()
            .contains("private text")
    );
}

#[test]
fn empty_and_invalid_inputs_cannot_bypass_evaluation_errors() {
    let mut expired = Work::<usize>::new(&|| true);
    let value = item("x", 0);
    assert!(expired.contains(&[], &value).is_err());
    assert!(expired.distinct::<i64>(vec![]).is_err());
    for mode in [SetOperation::Subset, SetOperation::Difference] {
        assert!(
            expired
                .set_operation::<i64>(vec![], &[], mode, None, "/expression", |i| i)
                .is_err()
        );
    }
    let mut work = Work::<usize>::new(&|| false);
    let number = Item {
        atom: Atom::Number(1),
        origin: None,
    };
    assert!(work.compare(&number, Relation::Eq, &value).is_err());
    assert!(
        work.replace(number.clone(), "a", "b", Replacement::All)
            .is_err()
    );
    assert!(Value::<i64>::Collection(Vec::new()).item().is_err());
    assert!(Value::Item(value.clone()).boolean().is_err());
    assert!(Value::Item(value).collection().is_err());
    assert!(number.clone().atom.path().is_err());
    assert!(Value::Item(number).string().is_err());
}

#[test]
fn set_operations_agree_with_a_linear_oracle_across_index_thresholds() {
    for n in [0, 1, 2, 15, 16, 17, 31, 40] {
        let series = |offset: i64, count: usize| {
            (0..count)
                .map(|i| Item {
                    atom: Atom::Number((i as i64 * 7 + offset) % 41),
                    origin: Some(i),
                })
                .collect::<Vec<_>>()
        };
        let left = series(3, 2 * n);
        let right = series(7, n);
        let number = |item: &Item<'_, i64>| match item.atom {
            Atom::Number(n) => n,
            _ => unreachable!(),
        };
        let missing: Vec<_> = left
            .iter()
            .filter(|a| !right.iter().any(|b| number(a) == number(b)))
            .collect();
        for mode in [SetOperation::Subset, SetOperation::Difference] {
            let unique = matches!(mode, SetOperation::Difference);
            let mut seen = std::collections::BTreeSet::new();
            let origins = missing
                .iter()
                .filter(|m| !unique || seen.insert(number(m)))
                .map(|m| m.origin)
                .collect::<Vec<_>>();
            let mut work = Work::new(&|| false);
            let result = work
                .set_operation(left.clone(), &right, mode, None, "/expression", |i| i)
                .unwrap();
            if unique {
                let items = result.collection().unwrap();
                assert_eq!(items.iter().map(|i| i.origin).collect::<Vec<_>>(), origins);
            } else {
                assert_eq!(result.boolean().unwrap(), origins.is_empty());
            }
            if let Some(evidence) = work.missing_items {
                assert_eq!(evidence.total, origins.len());
                assert_eq!(evidence.omitted, origins.len().saturating_sub(16));
                assert_eq!(
                    evidence
                        .samples
                        .iter()
                        .map(|m| m.origin)
                        .collect::<Vec<_>>(),
                    origins[..origins.len().min(16)]
                );
            } else {
                assert!(origins.is_empty());
            }
        }
    }
}

#[test]
fn ordered_sets_keep_duplicates_and_recover_from_late_inversions() {
    let numbers = |keys: Vec<i64>| {
        keys.into_iter()
            .enumerate()
            .map(|(i, k)| Item {
                atom: Atom::Number(k),
                origin: Some(i),
            })
            .collect::<Vec<_>>()
    };
    // Repeat each key. Miss the first value, an interior pair and the tail.
    let left: Vec<_> = (0..72).flat_map(|i| [i, i]).collect();
    let right: Vec<_> = (1..=68).filter(|i| *i != 5).flat_map(|i| [i, i]).collect();
    for (invert_left, invert_right) in [(false, false), (true, false), (false, true), (true, true)]
    {
        let (mut a, mut b) = (left.clone(), right.clone());
        if invert_left {
            // After exhausting the right side, reintroduce a present key.
            *a.last_mut().unwrap() = 1;
        }
        if invert_right {
            // A late inversion adds a previously missing value.
            *b.last_mut().unwrap() = 5;
        }
        let lhs = numbers(a);
        let rhs = numbers(b);
        let wanted = match (invert_left, invert_right) {
            (false, false) => vec![0, 1, 10, 11, 138, 139, 140, 141, 142, 143],
            (true, false) => vec![0, 1, 10, 11, 138, 139, 140, 141, 142],
            (false, true) => vec![0, 1, 138, 139, 140, 141, 142, 143],
            (true, true) => vec![0, 1, 138, 139, 140, 141, 142],
        };
        for mode in [SetOperation::Subset, SetOperation::Difference] {
            let unique = matches!(mode, SetOperation::Difference);
            let mut work = Work::new(&|| false);
            let value = work
                .set_operation(lhs.clone(), &rhs, mode, None, "/expression", |i| i)
                .unwrap();
            let expected: Vec<_> = wanted
                .iter()
                .copied()
                .filter(|i| !unique || i % 2 == 0)
                .map(Some)
                .collect();
            if unique {
                let items = value.collection().unwrap();
                assert_eq!(items.iter().map(|i| i.origin).collect::<Vec<_>>(), expected);
            } else {
                assert!(!value.boolean().unwrap());
            }
            let missing = work.missing_items.unwrap();
            assert_eq!(missing.total, expected.len());
            assert_eq!(
                missing.samples.iter().map(|s| s.origin).collect::<Vec<_>>(),
                expected
            );
        }
    }
}

#[test]
fn ordered_index_charges_comparisons_and_only_allocates_needed_buffers() {
    let n = 128;
    let mut values: Vec<_> = (0..n).map(|i| item(&format!("库/{i:04}"), i)).collect();
    let bytes = std::mem::size_of::<usize>() * n;
    let mut work = Work::<usize>::new(&|| false);
    let ScalarIndex::Presorted(indices) = work.ordered_indices(&values).unwrap() else {
        panic!("sorted paths should use one buffer")
    };
    assert!(indices.into_iter().eq(0..n));
    assert_eq!(work.materialized_bytes, bytes);
    assert_eq!(work.scanned_bytes, 2 * "库/0000".len() * (n - 1));
    assert_eq!(work.operations, n + n - 1);

    let mut steps = Work::<usize>::new(&|| false);
    steps.operations = MAX_STEPS - n;
    assert!(
        steps
            .ordered_indices(&values)
            .unwrap_err()
            .to_string()
            .contains("operations")
    );
    let mut scans = Work::<usize>::new(&|| false);
    scans.scanned_bytes = MAX_SCAN_BYTES;
    assert!(
        scans
            .ordered_indices(&values)
            .unwrap_err()
            .to_string()
            .contains("scanned bytes")
    );
    values.swap(n - 1, n - 2);
    let mut allocation = Work::<usize>::new(&|| false);
    allocation.materialized_bytes = MAX_FACT_BYTES - bytes;
    assert!(
        allocation
            .ordered_indices(&values)
            .unwrap_err()
            .to_string()
            .contains("materialized")
    );
    let mut late = Work::<usize>::new(&|| true);
    assert!(
        late.indexed_contains(
            &values,
            &ScalarIndex::Presorted(Vec::new()),
            &values[0],
            &mut Some(0)
        )
        .is_err()
    );
}

#[test]
fn ordered_lookup_keeps_long_repeated_values_within_the_scan_budget() {
    let mut right = (0..512)
        .map(|i| item(&format!("a{i:05}"), i))
        .collect::<Vec<_>>();
    right[256] = item(&format!("a00256{}", "z".repeat(3994)), 256);
    for last in [256, 0] {
        let mut left = vec![right[256].clone(); 2048];
        left[2047] = right[last].clone();
        let mut work = Work::<usize>::new(&|| false);
        let result = work
            .set_operation(
                left,
                &right,
                SetOperation::Subset,
                None,
                "/expression",
                |i| i,
            )
            .unwrap();
        assert!(result.boolean().unwrap());
        assert!(work.missing_items.is_none());
        // Each repeated comparison still charges both 4,000-byte values.
        assert!((2047 * 8000..=18 * 1024 * 1024).contains(&work.scanned_bytes));
    }
}

#[test]
fn nearby_probes_keep_the_predecessor_of_repeated_gaps() {
    let row = |i: usize, value: usize| Item {
        atom: Atom::Number(value as i64),
        origin: Some(i),
    };
    let left = (0..192).map(|i| row(i, i / 3)).collect();
    let right = (0..192).map(|i| row(i, i / 3 * 2)).collect::<Vec<_>>();
    let mut work = Work::new(&|| false);
    // Three equal keys per side. Missing odd keys must not repeatedly
    // restart a search of the entire index near the shared step limit.
    work.operations = MAX_STEPS - 1350;
    let result = work
        .set_operation(
            left,
            &right,
            SetOperation::Subset,
            None,
            "/expression",
            |i| i,
        )
        .unwrap();
    assert!(!result.boolean().unwrap());
    let missing = work.missing_items.unwrap();
    assert_eq!((missing.total, missing.omitted), (96, 80));
    assert_eq!(missing.samples[3].origin, Some(9));
}

#[test]
fn ordered_prefix_includes_odd_tails_without_reordering_equal_origins() {
    let mut values = (0..=128)
        .map(|i| item(&format!("p/{i:03}"), i))
        .collect::<Vec<_>>();
    // This inversion falls between pairs. The last value repeats an
    // earlier path whose first origin must survive the final merge.
    values[128] = item("p/003", 128);
    let mut work = Work::<usize>::new(&|| false);
    let ScalarIndex::Ordered(indices) = work.ordered_indices(&values).unwrap() else {
        panic!("the odd tail still needs merging");
    };
    assert!(indices.into_iter().eq((0..4).chain([128]).chain(4..128)));
    let distinct = work.distinct(values).unwrap();
    assert!(distinct.iter().map(|v| v.origin.unwrap()).eq(0..128));
}

#[test]
fn reversed_sets_still_fit_the_previous_operation_budget() {
    let row = |i| Item {
        atom: Atom::Number(i as i64),
        origin: Some(i),
    };
    let left = (0..160).rev().map(row).collect();
    let right = (0..160)
        .rev()
        .filter(|i| i % 5 != 0)
        .map(row)
        .collect::<Vec<_>>();
    let mut work = Work::new(&|| false);
    // The previous indexed implementation consumed 2,610 steps on
    // these operands. A speculative ordering pass would exceed it.
    work.operations = MAX_STEPS - 2_610;
    let result = work
        .set_operation(
            left,
            &right,
            SetOperation::Subset,
            None,
            "/expression",
            |i| i,
        )
        .unwrap();
    assert!(!result.boolean().unwrap());
    let gaps = work.missing_items.unwrap();
    assert_eq!((gaps.total, gaps.omitted), (32, 16));
    assert_eq!(gaps.samples[0].origin, Some(155));
}

#[test]
fn difference_keeps_first_sources_after_interleaved_matches_and_duplicates() {
    let mut work = Work::<usize>::new(&|| false);
    let left = ["ok", "β", "ok", "α", "β", "α"]
        .into_iter()
        .enumerate()
        .map(|(i, s)| item(s, i))
        .collect();
    let right = [item("ok", 0), item("ok", 1)];
    let items = work
        .set_operation(
            left,
            &right,
            SetOperation::Difference,
            None,
            "/assertion",
            |i| i,
        )
        .unwrap()
        .collection()
        .unwrap();
    let expected = vec![Some(1), Some(3)];
    assert_eq!(
        items.iter().map(|item| item.origin).collect::<Vec<_>>(),
        expected
    );
    let missing = work.missing_items.unwrap();
    assert_eq!(missing.total, 2);
    assert_eq!(
        missing
            .samples
            .iter()
            .map(|item| item.origin)
            .collect::<Vec<_>>(),
        expected
    );
    let mut expired = Work::<usize>::new(&|| true);
    assert!(
        expired
            .set_operation(
                vec![item("ok", 1)],
                &right,
                SetOperation::Difference,
                None,
                "/assertion",
                |i| i
            )
            .is_err()
    );
}

#[test]
fn text_comparisons_charge_both_operands_and_check_each_deadline() {
    let left = item("é", 0);
    let right = item("订单", 1);
    let bytes = "é".len() + "订单".len();
    let expired = std::cell::Cell::new(false);
    let clock = || expired.get();
    let mut work = Work::<usize>::new(&clock);
    work.operations = MAX_STEPS - 1;
    work.scanned_bytes = MAX_SCAN_BYTES - bytes;
    assert!(work.compare(&left, Relation::Ne, &right).unwrap());
    assert_eq!(work.operations, MAX_STEPS);
    assert_eq!(work.scanned_bytes, MAX_SCAN_BYTES);
    assert!(
        work.compare(&left, Relation::Eq, &left)
            .unwrap_err()
            .to_string()
            .contains("operations")
    );

    let mut work = Work::<usize>::new(&clock);
    work.scanned_bytes = MAX_SCAN_BYTES - bytes + 1;
    assert!(
        work.compare(&left, Relation::Eq, &right)
            .unwrap_err()
            .to_string()
            .contains("scanned bytes")
    );

    let mut work = Work::<usize>::new(&clock);
    assert!(work.compare(&right, Relation::Eq, &right).unwrap());
    assert_eq!(work.scanned_bytes, 2 * "订单".len());
    expired.set(true);
    let error = work.compare(&left, Relation::Eq, &right).unwrap_err();
    assert!(error.to_string().contains("deadline"));
    assert_eq!(work.operations, 1);
    assert_eq!(work.scanned_bytes, 2 * "订单".len());
}
