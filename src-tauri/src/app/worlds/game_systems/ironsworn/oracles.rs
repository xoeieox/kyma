use rand::Rng;

use super::data;

/// Roll a single oracle table by ID. Returns the result text, or None if the table doesn't exist.
pub fn roll_oracle(table_id: &str) -> Option<String> {
    let table = data::oracle_by_id(table_id)?;
    let mut rng = rand::thread_rng();
    let roll: u32 = rng.gen_range(1..=100);
    table
        .rows
        .iter()
        .find(|r| roll >= r.min && roll <= r.max)
        .map(|r| r.text.clone())
}

/// Roll multiple oracle tables. Returns pairs of (table_name, result_text).
pub fn roll_multiple(table_ids: &[&str]) -> Vec<(String, String)> {
    table_ids
        .iter()
        .filter_map(|id| {
            let table = data::oracle_by_id(id)?;
            let result = roll_oracle(id)?;
            Some((table.name.clone(), result))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_roll_oracle_returns_result() {
        let result = roll_oracle("classic/oracles/action_and_theme/action");
        assert!(result.is_some(), "rolling action oracle should return a result");
        assert!(!result.unwrap().is_empty());
    }

    #[test]
    fn test_roll_nonexistent_returns_none() {
        assert!(roll_oracle("nonexistent/table").is_none());
    }

    #[test]
    fn test_roll_multiple() {
        let results = roll_multiple(&[
            "classic/oracles/action_and_theme/action",
            "classic/oracles/action_and_theme/theme",
        ]);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].0, "Action");
        assert_eq!(results[1].0, "Theme");
    }
}
