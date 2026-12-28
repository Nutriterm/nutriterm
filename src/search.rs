use std::collections::HashMap;

use crate::db::Database;

/// Simple inflections used for complete words in the local food index.
/// A trailing prefix alone misses "cherries" for "cherry" and "egg"
/// for "eggs". Keep the original term even when it looks plural.
pub(crate) fn word_forms(word: &str) -> Vec<String> {
    let mut forms = vec![word.to_owned(), format!("{word}s"), format!("{word}es")];
    if let Some(stem) = word.strip_suffix('y') {
        forms.push(format!("{stem}ies"));
    }
    if let Some(stem) = word.strip_suffix("ies") {
        forms.push(format!("{stem}y"));
    } else if word.len() >= 4 && !word.ends_with("ss") && !word.ends_with("us") {
        if let Some(stem) = word.strip_suffix('s') {
            forms.push(stem.to_owned());
        }
    }
    forms
}

/// USDA lists the food first, then comma-separated descriptors.
/// Prefer "Oil, olive, ..." to a blend containing olive or a dish
/// made with it. Keep the SQL order for ties, including source priority.
pub(crate) fn prioritize_local(hits: &mut [(i64, String, Option<String>)], terms: &[String]) {
    let forms: Vec<_> = terms.iter().map(|word| word_forms(word)).collect();
    let phrase = terms.join(" ");
    hits.sort_by_cached_key(|(id, name, _)| {
        let matches = |i: usize, part: &str| forms[i].iter().any(|w| w.eq_ignore_ascii_case(part));
        // The distribution note is metadata, not a more specific food.
        let short = name
            .split(" (Includes foods for USDA")
            .next()
            .unwrap_or(name);
        let mut parts = short.split(',').map(str::trim);
        let head = parts.next().unwrap_or_default();
        let second = parts.clone().next().unwrap_or_default();
        let complete_name = forms.len() > 1
            && short.split(',').count() == forms.len()
            && short
                .split(',')
                .all(|part| (0..forms.len()).any(|i| matches(i, part.trim())));
        let direct = complete_name
            || head.eq_ignore_ascii_case(&phrase)
            || (forms.len() == 1 && matches(0, head))
            || (forms.len() == 2
                && ((matches(0, head) && parts.clone().any(|p| matches(1, p)))
                    || (matches(1, head)
                        && second
                            .split(|c: char| !c.is_alphanumeric())
                            .any(|word| matches(0, word)))));

        // Rank generic rows ahead of a particular variety. Plain foods
        // should also beat shorter fried, dried, or restaurant variants.
        let has = |tag: &str| parts.clone().any(|s| s.eq_ignore_ascii_case(tag));
        let priority = if !direct {
            if (0..forms.len()).any(|i| matches(i, head)) {
                5
            } else {
                6
            }
        } else if complete_name
            || short.ends_with("all commercial varieties")
            || short.ends_with("year round average")
        {
            0
        } else if second.eq_ignore_ascii_case("raw")
            || (second.eq_ignore_ascii_case("brewed") && parts.clone().count() == 1)
            || (second.eq_ignore_ascii_case("whole") && !has("dried"))
            || (forms.len() > 1 && has("plain"))
        {
            1
        } else if has("raw") {
            2
        } else if forms.len() > 1 && has("cooked") {
            3
        } else {
            4
        };
        (*id >= 0, priority)
    });
}

/// Interactive search accepts unfinished words. A name-based diary
/// write needs a whole-word match or an explicit id.
pub fn complete_match(query: &str, result: &SearchResult) -> bool {
    let words = |c: char| !c.is_alphanumeric();
    let mut terms = query.split(words).filter(|w| !w.is_empty()).peekable();
    terms.peek().is_some()
        && terms.all(|term| {
            let forms = word_forms(&term.to_ascii_lowercase());
            result
                .description
                .split(words)
                .chain(result.brand.as_deref().unwrap_or_default().split(words))
                .any(|part| forms.iter().any(|form| form.eq_ignore_ascii_case(part)))
        })
}

/// Ingredient mentions, brands and partial names are useful in search, but
/// a quick log should name the food itself (the first field in USDA names).
pub fn names_food(query: &str, description: &str) -> bool {
    let separator = |c: char| !c.is_alphanumeric();
    let head = description.split(',').next().unwrap_or_default();
    let mut words = head
        .split(separator)
        .filter(|word| !word.is_empty())
        .peekable();
    words.peek().is_some()
        && words.all(|word| {
            let forms = word_forms(&word.to_ascii_lowercase());
            query
                .split(separator)
                .any(|q| forms.iter().any(|f| f.eq_ignore_ascii_case(q)))
        })
}

/// The same weight of a raw and a cooked food can represent very
/// different quantities. Never choose between those by name length.
pub fn other_preparation<'a>(query: &str, hits: &'a [SearchResult]) -> Option<&'a SearchResult> {
    fn raw(name: &str) -> Option<bool> {
        name.split(',').find_map(|part| {
            let mut words = part.split_whitespace();
            match words.next()?.to_ascii_lowercase().as_str() {
                "raw" | "uncooked" => Some(true),
                // Such as dry couscous, but not dry roasted nuts or a dry mix
                "dry" if words.next().is_none_or(|word| word.starts_with('(')) => Some(true),
                "cooked" => Some(false),
                _ => None,
            }
        })
    }
    let first = hits.first()?;
    if first.food_id < 0 || first.description.eq_ignore_ascii_case(query.trim()) {
        return None;
    }
    let is_raw = raw(&first.description)?;
    let (head, _) = first.description.split_once(',')?;
    hits[1..].iter().find(|other| {
        other
            .description
            .split_once(',')
            .is_some_and(|(name, _)| head.eq_ignore_ascii_case(name))
            && raw(&other.description) == Some(!is_raw)
            && complete_match(query, other)
    })
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub food_id: i64,
    pub description: String,
    pub score: u32,
    pub brand: Option<String>,
    /// A food from outside the diary, which has no id there.
    pub packaged: Option<Box<crate::packaged::Packaged>>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RowMacros {
    pub kcal: Option<f64>,
    pub protein: Option<f64>,
    pub carbs: Option<f64>,
    pub fat: Option<f64>,
    /// For one serving, not for 100 g.
    pub per_serving: bool,
}

impl RowMacros {
    /// The kcal column, the same width known or unknown.
    pub fn kcal_cell(&self) -> String {
        match self.kcal {
            Some(kcal) => format!(" {:>4.0}kcal", kcal),
            None => format!(" {:>4}kcal", "?"),
        }
    }
}

#[derive(Default)]
pub struct FoodSearch {
    history: HashMap<i64, (u32, i64)>,
}

impl FoodSearch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_db(db: &Database) -> Self {
        // It only orders equally good matches, so a search works without it.
        Self {
            history: db.food_history().unwrap_or_default(),
        }
    }

    pub fn log_counts_score(&self, food_id: i64) -> u32 {
        self.history.get(&food_id).map_or(0, |entry| entry.0)
    }

    pub fn rank(
        &self,
        query: &str,
        candidates: Vec<(i64, String, Option<String>)>,
        limit: usize,
    ) -> Vec<SearchResult> {
        if query.is_empty() || candidates.is_empty() {
            return Vec::new();
        }
        let mut results: Vec<_> = candidates
            .into_iter()
            .map(|(food_id, description, brand)| SearchResult {
                food_id,
                description,
                score: self.log_counts_score(food_id),
                brand,
                packaged: None,
            })
            .collect();
        results.sort_by_key(|r| r.food_id >= 0);
        // Keep the catalog's ranking across exact, whole-word and prefix
        // matches. A favorite cannot jump over an exact name or a custom food.
        if !self.history.is_empty() {
            let class = |r: &SearchResult| {
                (
                    r.food_id < 0,
                    r.description.eq_ignore_ascii_case(query.trim()),
                    complete_match(query, r),
                )
            };
            for group in results.chunk_by_mut(|a, b| class(a) == class(b)) {
                group.sort_by_key(|r| std::cmp::Reverse(self.history.get(&r.food_id).copied()));
            }
        }
        results.truncate(limit);
        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_preserves_exact_matches_and_prefers_complete_words() {
        let search = FoodSearch {
            history: HashMap::from([(1, (5, 9)), (2, (2, 3)), (3, (2, 8)), (5, (1, 12))]),
        };
        let foods = [
            (4, "Apple"),
            (2, "Apple pie"),
            (3, "Apple juice"),
            (5, "Apple cake"),
            (1, "Applesauce"),
        ];
        assert_eq!(ranked_ids(&search, "apple", &foods), vec![4, 3, 2, 5, 1]);
    }

    #[test]
    fn the_kcal_column_keeps_its_width_when_unknown() {
        let known = RowMacros {
            kcal: Some(9999.0),
            ..RowMacros::default()
        };
        let unknown = RowMacros {
            kcal: None,
            ..known.clone()
        };
        assert_eq!(unknown.kcal_cell(), "    ?kcal");
        assert_eq!(unknown.kcal_cell().len(), known.kcal_cell().len());
    }

    fn test_candidates() -> Vec<(i64, String, Option<String>)> {
        vec![
            (1, "Chicken breast, raw".to_string(), None),
            (2, "Chicken thigh, raw".to_string(), None),
            (3, "Beef, ground, 80% lean".to_string(), None),
            (4, "Banana, raw".to_string(), None),
            (9, "Apples, raw, with skin".to_string(), None),
            (10, "Apple juice, canned or bottled".to_string(), None),
            (11, "Applesauce, canned, sweetened".to_string(), None),
            (12, "Apple pie, commercially prepared".to_string(), None),
        ]
    }

    #[test]
    fn test_empty_query_returns_nothing() {
        let search = FoodSearch::new();
        assert!(search.rank("", test_candidates(), 10).is_empty());
    }

    fn ranked_ids(search: &FoodSearch, query: &str, candidates: &[(i64, &str)]) -> Vec<i64> {
        let candidates = candidates
            .iter()
            .map(|(id, desc)| (*id, desc.to_string(), None))
            .collect();
        search
            .rank(query, candidates, 10)
            .iter()
            .map(|r| r.food_id)
            .collect()
    }

    #[test]
    fn rank_keeps_the_order_search_foods_gave() {
        let search = FoodSearch::new();
        let order = [
            (171719, "Cherries, sweet, raw"),
            (167807, "Cherry juice, tart"),
            (173240, "Pie, fried pies, cherry"),
        ];
        assert_eq!(
            ranked_ids(&search, "cherry", &order),
            vec![171719, 167807, 173240]
        );
    }

    #[test]
    fn rank_puts_custom_foods_on_top() {
        let search = FoodSearch::new();
        let order = [(171719, "Cherries, sweet, raw"), (-3, "My cherry smoothie")];
        assert_eq!(ranked_ids(&search, "cherry", &order), vec![-3, 171719]);
    }

    #[test]
    fn test_chicken_returns_raw_first() {
        let search = FoodSearch::new();
        let candidates = vec![
            (1, "Chicken breast, raw".to_string(), None),
            (2, "Chicken thigh, raw".to_string(), None),
        ];
        let results = search.rank("chicken", candidates, 10);
        assert!(!results.is_empty());
        assert!(results[0].food_id == 1 || results[0].food_id == 2);
    }

    #[test]
    fn test_history_boost() {
        let mut search = FoodSearch::new();
        search.history.insert(10, (20, 21));

        let results = search.rank("apple", test_candidates().split_off(4), 10);
        assert_eq!(results[0].food_id, 10);
    }

    #[test]
    fn test_limit() {
        let search = FoodSearch::new();
        let results = search.rank("chicken", test_candidates(), 1);
        assert!(results.len() <= 1);
    }
}
