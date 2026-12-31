#[cfg(test)]
mod tests {
    use crate::challenges::{complete_comp, find_challenges};
    use crate::virtuoso_optimizer::{
        build_catalog, build_report, mastery_from_records, optimize_from_catalog,
        MasteryRecord, COMPLETION_MASTERY,
    };
    use crate::tools::vec_to_set;
    use std::collections::HashMap;

    #[test]
    fn test_complete_comp() {
        // only used for debugging no actual unit test

        // let result = complete_comp(vec_to_set(vec![303407,303509]), vec_to_set(vec![]), 10);
        // let result = complete_comp(vec_to_set(vec![303401]), vec_to_set(vec![166, 103, 266, 22]), 10000);
        // let result = complete_comp(vec_to_set(vec![303501]), vec_to_set(vec![]), 10000);
        // let result = complete_comp(vec_to_set(vec![303401, 303402, 303403, 303404]), vec_to_set(vec![]), 100);
        // let result = complete_comp(vec_to_set(vec![303401]), vec_to_set(vec![166, 22, 136, 432]), 1000);
        let result = complete_comp(vec_to_set(vec![303408]), vec_to_set(vec![40]), 100);

        for (nb_challenges, comps) in &result {
            println!("{}: {}", nb_challenges, comps.len());
        }

        assert!(true);
    }

    #[test]
    fn test_find_challenges() {
        assert_eq!(find_challenges(&vec_to_set(vec![432, 233, 99])), vec_to_set(vec![303401, 303402, 303403]));
        assert_eq!(find_challenges(&vec_to_set(vec![432, 233, 136])), vec_to_set(vec![303401, 303402]));
        assert_eq!(find_challenges(&vec_to_set(vec![166, 141, 161, 33, 133])), vec_to_set(vec![]));
    }

    #[test]
    fn test_virtuoso_catalog() {
        let catalog = build_catalog().expect("catalog");
        assert_eq!(catalog.len(), 173);
        let available = [46, 60, 75, 33, 43, 46];
        for (tag, expected) in available.iter().enumerate() {
            assert_eq!(
                catalog.iter().filter(|c| c.tags.contains(&tag)).count(),
                *expected as usize
            );
        }
    }

    #[test]
    fn test_virtuoso_deterministic_mastery() {
        let catalog = build_catalog().expect("catalog");
        let mastery: HashMap<i32, i64> = catalog
            .iter()
            .map(|c| {
                let points = ((c.key as i64 * 9973 + 12345) % 300_000).max(0);
                (c.key, points)
            })
            .collect();
        let result = optimize_from_catalog(&catalog, &mastery).expect("optimize");
        assert_eq!(result.c_star, 1_101_559);
        assert_eq!(result.n_star, 156);
        assert_eq!(result.p_star, 25_286_575);
        let report = build_report(&catalog, &mastery, &result).expect("report");
        assert_eq!(report.selected.len(), 156);
        assert_eq!(report.mastery_still_needed, result.c_star);
        assert_eq!(report.current_virtuoso_mastery, result.p_star);
        assert_eq!(report.reachable_met, report.reachable_total);
    }

    #[test]
    fn test_mastery_records_duplicate_and_unknown() {
        let records = vec![
            MasteryRecord {
                champion_id: 266,
                champion_points: 100,
            },
            MasteryRecord {
                champion_id: 266,
                champion_points: 250,
            },
            MasteryRecord {
                champion_id: 999_999,
                champion_points: 123,
            },
        ];
        let mastery = mastery_from_records(&records).expect("mastery");
        assert_eq!(mastery.get(&266), Some(&250));
        assert_eq!(mastery.get(&999_999), Some(&123));
        assert!(mastery_from_records(&[MasteryRecord {
            champion_id: 266,
            champion_points: -1,
        }])
        .is_err());
    }

    #[test]
    fn test_virtuoso_all_zero_mastery() {
        let catalog = build_catalog().expect("catalog");
        let mastery = HashMap::new();
        let result = optimize_from_catalog(&catalog, &mastery).expect("optimize");
        assert_eq!(result.c_star, 11_491_200);
        assert_eq!(result.n_star, 152);
        assert_eq!(result.p_star, 0);
        assert_eq!(result.c_star, 152 * COMPLETION_MASTERY);

        let report = build_report(&catalog, &mastery, &result).expect("report");
        assert_eq!(report.selected.len(), 152);
        assert_eq!(report.already_complete, 0);
        assert_eq!(report.mastery_still_needed, 11_491_200);
        assert_eq!(report.requested_met, 270);
        assert_eq!(report.requested_total, 280);
        assert_eq!(report.requested_full, 5);
        assert_eq!(report.reachable_met, 270);
        assert_eq!(report.reachable_total, 270);
        assert_eq!(report.reachable_full, 6);
        let goals: Vec<i64> = report.tags.iter().map(|t| t.goal).collect();
        assert_eq!(goals, vec![45, 60, 65, 30, 30, 40]);
    }
}
