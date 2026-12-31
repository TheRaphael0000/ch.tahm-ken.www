use std::collections::HashMap;

use microlp::{
    ComparisonOp, OptimizationDirection, Problem, SolutionStatus, SolveOptions, SolveOutcome,
    TerminationReason, Variable,
};
use serde::{Deserialize, Serialize};
use wasm_bindgen::JsValue;

use crate::data::get_challenges;

pub const COMPLETION_MASTERY: i64 = 75_600;
pub const CANONICAL_TAGS: [&str; 6] =
    ["Assassin", "Fighter", "Mage", "Marksman", "Support", "Tank"];
pub const REQUESTED_QUOTAS: [i64; 6] = [45, 70, 65, 30, 30, 40];

const TAG_CHALLENGE_IDS: [&str; 6] = [
    "303408-Assassin",
    "303408-Fighter",
    "303408-Mage",
    "303408-Marksman",
    "303408-Support",
    "303408-Tank",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Champion {
    pub key: i32,
    /// Canonical tag indices, in ascending order.
    pub tags: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct VirtuosoOptimization {
    pub c_star: i64,
    pub n_star: i64,
    pub p_star: i64,
    pub selected: Vec<bool>,
}

#[derive(Deserialize)]
pub struct MasteryRecord {
    #[serde(rename = "championId", alias = "champion_id")]
    pub champion_id: i32,
    #[serde(
        default,
        rename = "championPoints",
        alias = "champion_points",
        alias = "points",
        alias = "mastery"
    )]
    pub champion_points: i64,
}

#[derive(Deserialize)]
struct PlayerMasteryData {
    #[serde(default, alias = "championMasteries")]
    champion_masteries: Vec<MasteryRecord>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum MasteryInput {
    List(Vec<MasteryRecord>),
    PlayerData(PlayerMasteryData),
}

#[derive(Serialize, Clone, Debug)]
pub struct TagReport {
    pub tag: String,
    pub wanted: i64,
    pub available: i64,
    pub goal: i64,
    pub picked: i64,
    pub short: i64,
    pub extra: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct SelectedChampion {
    pub rank: u32,
    pub key: i32,
    pub tags: Vec<String>,
    pub current_mastery: i64,
    pub needed: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct VirtuosoReport {
    pub mastery_still_needed: i64,
    pub virtuoso_size: i64,
    pub current_virtuoso_mastery: i64,
    pub already_complete: i64,
    pub selected: Vec<SelectedChampion>,
    pub tags: Vec<TagReport>,
    pub requested_met: i64,
    pub requested_total: i64,
    pub requested_full: i64,
    pub reachable_met: i64,
    pub reachable_total: i64,
    pub reachable_full: i64,
}

pub fn build_catalog() -> Result<Vec<Champion>, String> {
    let challenges = get_challenges();
    let mut tags_by_key: HashMap<i32, Vec<usize>> = HashMap::new();

    for (tag_index, challenge_id) in TAG_CHALLENGE_IDS.iter().enumerate() {
        let champions = challenges
            .get(*challenge_id)
            .ok_or_else(|| format!("missing champion tag data for {challenge_id}"))?;
        for &key in champions {
            let tags = tags_by_key.entry(key).or_default();
            if !tags.contains(&tag_index) {
                tags.push(tag_index);
            }
        }
    }

    if tags_by_key.is_empty() {
        return Err("champion catalog is empty".to_string());
    }

    let mut catalog: Vec<Champion> = tags_by_key
        .into_iter()
        .map(|(key, mut tags)| {
            tags.sort_unstable();
            Champion { key, tags }
        })
        .collect();
    catalog.sort_by_key(|champion| champion.key);
    Ok(catalog)
}

pub fn mastery_from_records(
    records: &[MasteryRecord],
) -> Result<HashMap<i32, i64>, String> {
    let mut mastery: HashMap<i32, i64> = HashMap::new();
    for record in records {
        if record.champion_points < 0 {
            return Err(format!(
                "mastery for champion {} must be a non-negative integer, got {}",
                record.champion_id, record.champion_points
            ));
        }
        // Unknown champion IDs are ignored. Duplicate IDs resolve to the maximum.
        mastery
            .entry(record.champion_id)
            .and_modify(|current| {
                if record.champion_points > *current {
                    *current = record.champion_points;
                }
            })
            .or_insert(record.champion_points);
    }
    Ok(mastery)
}

fn round_objective(value: f64, stage: &str) -> Result<i64, String> {
    if !value.is_finite() {
        return Err(format!("{stage}: solver returned a non-finite objective"));
    }
    let rounded = value.round();
    if rounded < i64::MIN as f64 || rounded > i64::MAX as f64 {
        return Err(format!("{stage}: solver objective is outside i64 range"));
    }
    Ok(rounded as i64)
}

#[derive(Clone, Copy)]
enum Stage {
    MinCost,
    MinSize { c_star: i64 },
    MaxMastery { c_star: i64, n_star: i64 },
}

fn solve_stage(
    stage_name: &str,
    catalog: &[Champion],
    goals: &[i64; 6],
    costs: &[i64],
    mastery_points: &[i64],
    stage: Stage,
) -> Result<(Vec<bool>, f64), String> {
    let mut problem = Problem::new(OptimizationDirection::Minimize);
    let vars: Vec<Variable> = (0..catalog.len())
        .map(|i| {
            let objective = match stage {
                Stage::MinCost => costs[i] as f64,
                Stage::MinSize { .. } => 1.0,
                Stage::MaxMastery { .. } => -(mastery_points[i] as f64),
            };
            problem.add_binary_var(objective)
        })
        .collect();

    // Quota constraints: sum(x_i for champions carrying tag t) >= goal_t
    for (tag, &goal) in goals.iter().enumerate() {
        if goal <= 0 {
            continue;
        }
        let terms: Vec<(Variable, f64)> = catalog
            .iter()
            .enumerate()
            .filter(|(_, champion)| champion.tags.contains(&tag))
            .map(|(i, _)| (vars[i], 1.0))
            .collect();
        problem.add_constraint(terms, ComparisonOp::Ge, goal as f64);
    }

    // Stage 2 and 3: cost(x) == C*
    match stage {
        Stage::MinCost => {}
        Stage::MinSize { c_star } | Stage::MaxMastery { c_star, .. } => {
            let terms: Vec<(Variable, f64)> = (0..catalog.len())
                .filter(|&i| costs[i] != 0)
                .map(|i| (vars[i], costs[i] as f64))
                .collect();
            if !terms.is_empty() {
                problem.add_constraint(terms, ComparisonOp::Eq, c_star as f64);
            } else if c_star != 0 {
                return Err(format!(
                    "{stage_name}: impossible cost constraint {c_star} with all zero costs"
                ));
            }
        }
    }

    // Stage 3: size(x) == N*
    if let Stage::MaxMastery { n_star, .. } = stage {
        let terms: Vec<(Variable, f64)> = vars.iter().map(|&var| (var, 1.0)).collect();
        problem.add_constraint(terms, ComparisonOp::Eq, n_star as f64);
    }

    let mut options = SolveOptions::default();
    options.mip_gap = 0.0;
    let outcome = problem
        .solve_with(options)
        .map_err(|error| format!("{stage_name}: solver error: {error}"))?;

    let solution = match outcome {
        SolveOutcome::Solution(solution) => solution,
        SolveOutcome::Interrupted(interrupted) => {
            return Err(format!(
                "{stage_name}: solver did not reach an optimal solution ({:?})",
                interrupted.termination_reason()
            ));
        }
    };

    if solution.status() != SolutionStatus::Optimal
        || solution.termination_reason() != TerminationReason::ProvenOptimal
    {
        return Err(format!(
            "{stage_name}: solver returned a non-optimal solution ({:?}, {:?})",
            solution.status(),
            solution.termination_reason()
        ));
    }

    let values: Vec<f64> = vars.iter().map(|&var| solution.var_value(var)).collect();
    for (i, &value) in values.iter().enumerate() {
        if value.abs() > 1e-5 && (value - 1.0).abs() > 1e-5 {
            return Err(format!(
                "{stage_name}: variable {i} is not binary within tolerance (value {value})"
            ));
        }
    }
    let selected: Vec<bool> = values.iter().map(|&value| value > 0.5).collect();
    Ok((selected, solution.objective()))
}

pub fn optimize_from_catalog(
    catalog: &[Champion],
    mastery: &HashMap<i32, i64>,
) -> Result<VirtuosoOptimization, String> {
    if catalog.is_empty() {
        return Err("champion catalog is empty".to_string());
    }
    for (i, champion) in catalog.iter().enumerate() {
        if i > 0 && catalog[i - 1].key >= champion.key {
            return Err(format!(
                "champion keys are not strictly ascending ({} after {})",
                champion.key, catalog[i - 1].key
            ));
        }
    }

    let m = catalog.len();
    let mut mastery_points = Vec::with_capacity(m);
    let mut costs = Vec::with_capacity(m);
    for champion in catalog {
        let points = mastery.get(&champion.key).copied().unwrap_or(0);
        if points < 0 {
            return Err(format!(
                "mastery for champion {} must be non-negative, got {}",
                champion.key, points
            ));
        }
        mastery_points.push(points);
        costs.push((COMPLETION_MASTERY - points).max(0));
    }

    let mut available = [0i64; 6];
    for champion in catalog {
        for &tag in &champion.tags {
            available[tag] += 1;
        }
    }
    let mut goals = [0i64; 6];
    for tag in 0..6 {
        goals[tag] = REQUESTED_QUOTAS[tag].min(available[tag]);
    }

    // Stage 1 — minimize completion mastery still needed.
    let (selected_1, objective_1) = solve_stage(
        "stage 1",
        catalog,
        &goals,
        &costs,
        &mastery_points,
        Stage::MinCost,
    )?;
    let c_star: i64 = catalog
        .iter()
        .enumerate()
        .filter(|(i, _)| selected_1[*i])
        .try_fold(0i64, |acc, (i, _)| {
            acc.checked_add(costs[i])
                .ok_or_else(|| "stage 1: completion cost overflow".to_string())
        })?;
    if round_objective(objective_1, "stage 1")? != c_star {
        return Err(format!(
            "stage 1: solver objective {objective_1} does not match recomputed cost {c_star}"
        ));
    }
    validate_tag_goals(catalog, &goals, &selected_1, "stage 1")?;

    // Stage 2 — minimize virtuoso size at minimum cost C*.
    let (selected_2, objective_2) = solve_stage(
        "stage 2",
        catalog,
        &goals,
        &costs,
        &mastery_points,
        Stage::MinSize { c_star },
    )?;
    let n_star_before = round_objective(objective_2, "stage 2")?;
    let n_star: i64 = selected_2.iter().filter(|&&s| s).count() as i64;
    if n_star_before != n_star {
        return Err(format!(
            "stage 2: solver objective {n_star_before} does not match recomputed size {n_star}"
        ));
    }
    validate_cost(&costs, &selected_2, c_star, "stage 2")?;
    validate_tag_goals(catalog, &goals, &selected_2, "stage 2")?;

    // Stage 3 — maximize current virtuoso mastery at C* and N*.
    let (selected_3, objective_3) = solve_stage(
        "stage 3",
        catalog,
        &goals,
        &costs,
        &mastery_points,
        Stage::MaxMastery { c_star, n_star },
    )?;
    let p_star: i64 = catalog
        .iter()
        .enumerate()
        .filter(|(i, _)| selected_3[*i])
        .try_fold(0i64, |acc, (i, _)| {
            acc.checked_add(mastery_points[i])
                .ok_or_else(|| "stage 3: mastery total overflow".to_string())
        })?;
    let reported_p_star = -round_objective(objective_3, "stage 3")?;
    if reported_p_star != p_star {
        return Err(format!(
            "stage 3: solver objective {} does not match recomputed mastery {p_star}",
            -objective_3
        ));
    }
    validate_virtuoso(
        catalog,
        &goals,
        &costs,
        &mastery_points,
        &selected_3,
        c_star,
        n_star,
        p_star,
    )?;

    Ok(VirtuosoOptimization {
        c_star,
        n_star,
        p_star,
        selected: selected_3,
    })
}

fn validate_tag_goals(
    catalog: &[Champion],
    goals: &[i64; 6],
    selected: &[bool],
    stage: &str,
) -> Result<(), String> {
    let mut picked = [0i64; 6];
    for (i, champion) in catalog.iter().enumerate() {
        if selected[i] {
            for &tag in &champion.tags {
                picked[tag] += 1;
            }
        }
    }
    for tag in 0..6 {
        if picked[tag] < goals[tag] {
            return Err(format!(
                "{stage}: tag {} quota failed (picked {}, goal {})",
                CANONICAL_TAGS[tag], picked[tag], goals[tag]
            ));
        }
    }
    Ok(())
}

fn validate_cost(
    costs: &[i64],
    selected: &[bool],
    c_star: i64,
    stage: &str,
) -> Result<(), String> {
    let cost: i64 = costs
        .iter()
        .enumerate()
        .filter(|(i, _)| selected[*i])
        .try_fold(0i64, |acc, (_, &c)| {
            acc.checked_add(c)
                .ok_or_else(|| format!("{stage}: completion cost overflow"))
        })?;
    if cost != c_star {
        return Err(format!(
            "{stage}: recomputed completion cost {cost} does not equal C* {c_star}"
        ));
    }
    Ok(())
}

fn validate_virtuoso(
    catalog: &[Champion],
    goals: &[i64; 6],
    costs: &[i64],
    mastery_points: &[i64],
    selected: &[bool],
    c_star: i64,
    n_star: i64,
    p_star: i64,
) -> Result<(), String> {
    let count = selected.iter().filter(|&&s| s).count() as i64;
    if count != n_star {
        return Err(format!(
            "stage 3: selected count {count} does not equal N* {n_star}"
        ));
    }
    validate_tag_goals(catalog, goals, selected, "stage 3")?;
    validate_cost(costs, selected, c_star, "stage 3")?;
    let mastery: i64 = mastery_points
        .iter()
        .enumerate()
        .filter(|(i, _)| selected[*i])
        .try_fold(0i64, |acc, (_, &p)| {
            acc.checked_add(p)
                .ok_or_else(|| "stage 3: mastery total overflow".to_string())
        })?;
    if mastery != p_star {
        return Err(format!(
            "stage 3: recomputed mastery {mastery} does not equal P* {p_star}"
        ));
    }
    Ok(())
}

pub fn build_report(
    catalog: &[Champion],
    mastery: &HashMap<i32, i64>,
    optimization: &VirtuosoOptimization,
) -> Result<VirtuosoReport, String> {
    let selected = &optimization.selected;
    let mut mastery_points = Vec::with_capacity(catalog.len());
    let mut needed_points = Vec::with_capacity(catalog.len());
    for champion in catalog {
        let points = mastery.get(&champion.key).copied().unwrap_or(0);
        mastery_points.push(points);
        needed_points.push((COMPLETION_MASTERY - points).max(0));
    }

    let mut available = [0i64; 6];
    let mut picked = [0i64; 6];
    for (i, champion) in catalog.iter().enumerate() {
        for &tag in &champion.tags {
            available[tag] += 1;
            if selected[i] {
                picked[tag] += 1;
            }
        }
    }

    let mut tags = Vec::with_capacity(6);
    let mut requested_met = 0i64;
    let mut requested_total = 0i64;
    let mut requested_full = 0i64;
    let mut reachable_met = 0i64;
    let mut reachable_total = 0i64;
    let mut reachable_full = 0i64;
    for tag in 0..6 {
        let wanted = REQUESTED_QUOTAS[tag];
        let goal = wanted.min(available[tag]);
        let picked_t = picked[tag];
        let short = (goal - picked_t).max(0);
        let extra = (picked_t - goal).max(0);
        tags.push(TagReport {
            tag: CANONICAL_TAGS[tag].to_string(),
            wanted,
            available: available[tag],
            goal,
            picked: picked_t,
            short,
            extra,
        });

        requested_met += picked_t.min(wanted);
        requested_total += wanted;
        if picked_t >= wanted {
            requested_full += 1;
        }
        reachable_met += picked_t.min(goal);
        reachable_total += goal;
        if picked_t >= goal {
            reachable_full += 1;
        }
    }

    let mut selected_champions: Vec<SelectedChampion> = catalog
        .iter()
        .enumerate()
        .filter(|(i, _)| selected[*i])
        .map(|(i, champion)| SelectedChampion {
            rank: 0,
            key: champion.key,
            tags: champion
                .tags
                .iter()
                .map(|&tag| CANONICAL_TAGS[tag].to_string())
                .collect(),
            current_mastery: mastery_points[i],
            needed: needed_points[i],
        })
        .collect();

    selected_champions.sort_by(|a, b| {
        b.current_mastery
            .cmp(&a.current_mastery)
            .then_with(|| a.key.cmp(&b.key))
    });
    for (i, champion) in selected_champions.iter_mut().enumerate() {
        champion.rank = (i + 1) as u32;
    }

    let already_complete = selected_champions
        .iter()
        .filter(|champion| champion.current_mastery >= COMPLETION_MASTERY)
        .count() as i64;

    Ok(VirtuosoReport {
        mastery_still_needed: optimization.c_star,
        virtuoso_size: optimization.n_star,
        current_virtuoso_mastery: optimization.p_star,
        already_complete,
        selected: selected_champions,
        tags,
        requested_met,
        requested_total,
        requested_full,
        reachable_met,
        reachable_total,
        reachable_full,
    })
}

pub fn optimize_with_records(
    catalog: &[Champion],
    records: &[MasteryRecord],
) -> Result<VirtuosoReport, String> {
    let mastery = mastery_from_records(records)?;
    let optimization = optimize_from_catalog(catalog, &mastery)?;
    build_report(catalog, &mastery, &optimization)
}

fn parse_mastery_input(input: &JsValue) -> Result<Vec<MasteryRecord>, String> {
    if input.is_null() || input.is_undefined() {
        return Ok(Vec::new());
    }
    let parsed: MasteryInput = serde_wasm_bindgen::from_value(input.clone())
        .map_err(|error| format!("invalid mastery data: {error}"))?;
    Ok(match parsed {
        MasteryInput::List(records) => records,
        MasteryInput::PlayerData(data) => data.champion_masteries,
    })
}

#[wasm_bindgen::prelude::wasm_bindgen]
pub fn optimize_virtuoso(mastery_data: JsValue) -> Result<JsValue, JsValue> {
    let records = parse_mastery_input(&mastery_data).map_err(|error| JsValue::from_str(&error))?;
    let catalog = build_catalog().map_err(|error| JsValue::from_str(&error))?;
    let report =
        optimize_with_records(&catalog, &records).map_err(|error| JsValue::from_str(&error))?;
    serde_wasm_bindgen::to_value(&report)
        .map_err(|error| JsValue::from_str(&format!("failed to serialize virtuoso report: {error}")))
}
