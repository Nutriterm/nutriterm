//! Packaged foods from outside the diary: the downloaded Open Food Facts
//! library and its online search. They are ranked to sit beside the foods the
//! diary already has, and saved with it once one is logged.
use crate::db::IMPORTED_FOOD_ID_TOP;
use crate::food_facts::{Product, Unit};
use crate::nutrition::{CARBOHYDRATE, ENERGY_KCAL, PROTEIN, TOTAL_FAT};
use crate::search::RowMacros;
use serde_json::{json, Value};
use std::cmp::Reverse;
use std::collections::HashSet;

/// How many of the diary's own matches can come before the packaged foods.
const LEAD: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct Packaged {
    pub gtin: String,
    pub food: Product,
    /// Where the library's product is sold, like "FR".
    pub country: Option<String>,
}

impl Packaged {
    /// The serving on the label, or 100 g of what has none.
    pub fn portion(&self) -> (String, f64) {
        let grams = self.food.serving.unwrap_or(100.0);
        match (self.food.per, self.food.serving) {
            (Unit::G, Some(_)) => ("serving".into(), grams),
            (Unit::G, None) => ("100 g".into(), grams),
            (Unit::Ml, _) => (format!("{} ml", (grams * 100.0).round() / 100.0), grams),
        }
    }

    pub fn macros(&self) -> RowMacros {
        let amount = |id| self.food.nutrients.get(&id).copied();
        RowMacros {
            kcal: amount(ENERGY_KCAL),
            protein: amount(PROTEIN),
            carbs: amount(CARBOHYDRATE),
            fat: amount(TOTAL_FAT),
            per_serving: false,
        }
    }

    /// In the form of a search result, with everything needed to save it.
    pub fn hit(&self) -> Value {
        let (portion, grams) = self.portion();
        let macros = self.macros();
        json!({
            "gtin":self.gtin, "description":self.food.name, "brand":self.food.brand,
            "nutrients":self.food.nutrients, "per":self.food.per,
            "default_portion":{"description":portion, "gram_weight":grams},
            "kcal":macros.kcal, "protein":macros.protein, "carbs":macros.carbs, "fat":macros.fat,
        })
    }
}

/// The typed words in small letters with single spaces between them.
pub fn words(typed: &str) -> String {
    typed
        .split(|c: char| !(c.is_alphanumeric() || is_mark(c)))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Marks that follow the letter they belong to.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{20d0}'..='\u{20ff}')
}

const PLAIN: [(char, &str); 16] = [
    ('a', "àáâãäåāăą"),
    ('c', "çćĉċč"),
    ('d', "ďđ"),
    ('e', "èéêëēĕėęě"),
    ('g', "ĝğġģ"),
    ('i', "ìíîïĩīĭįı"),
    ('k', "ķ"),
    ('l', "ĺļľŀł"),
    ('n', "ñńņňŉ"),
    ('o', "òóôõöøōŏő"),
    ('r', "ŕŗř"),
    ('s', "śŝşšș"),
    ('t', "ţťŧț"),
    ('u', "ùúûüũūŭůűų"),
    ('y', "ýÿŷ"),
    ('z', "źżž"),
];

/// Words to compare, without accents or apostrophes.
fn plain(text: &str) -> String {
    let letters: String = text
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\'' | '’') && !is_mark(*c))
        .map(|c| {
            let same = |(_, accented): &&(char, &str)| accented.contains(c);
            if c.is_ascii() {
                c
            } else {
                PLAIN.iter().find(same).map_or(c, |(letter, _)| *letter)
            }
        })
        .collect();
    words(&letters)
}

/// Whether a food is named for what was typed: a part of its name starts with
/// one of the words. A cookie "with chocolate hazelnut spread" isn't chocolate.
pub fn named(query: &str, name: &str) -> bool {
    let query = plain(query);
    let mut words = query.split(' ').map(|word| match word.strip_suffix('s') {
        Some(one) if word.chars().count() > 3 => one,
        _ => word,
    });
    let parts: Vec<_> = name.split([',', '(']).map(plain).collect();
    words.any(|word| parts.iter().any(|part| part.starts_with(word)))
}

/// Whether a match belongs before the packaged foods: a food the user made, or
/// one that is named for the words.
pub fn leads(query: &str, id: i64, name: &str) -> bool {
    (IMPORTED_FOOD_ID_TOP + 1..0).contains(&id) || named(query, name)
}

/// How many of the diary's own matches go before the packaged foods: down to
/// the last one the user made or that is named for the words.
pub fn lead<'a>(query: &str, matches: impl Iterator<Item = (i64, &'a str)>) -> usize {
    let close = |(id, name): (i64, &str)| leads(query, id, name);
    let matches: Vec<bool> = matches.take(LEAD).map(close).collect();
    matches
        .iter()
        .rposition(|close| *close)
        .map_or(0, |i| i + 1)
}

/// Best names first. Among equally good ones, products sold in `region` come
/// first and then the shorter name. A product that is listed for several
/// countries is kept once.
pub fn rank(query: &str, region: Option<&str>, foods: Vec<Packaged>) -> Vec<Packaged> {
    let query = plain(query);
    let mut rows: Vec<_> = foods
        .into_iter()
        .map(|item| {
            let (name, brand) = (plain(&item.food.name), plain(&item.food.brand));
            let full = format!("{brand} {name}");
            let rank = if name == query || full == query || format!("{name} {brand}") == query {
                0
            } else if name.starts_with(&query) || full.starts_with(&query) || brand == query {
                1
            } else if name.contains(&query) || brand.starts_with(&query) {
                2
            } else {
                3
            };
            let here = item.country.is_some() && item.country.as_deref() == region;
            let order = (rank, Reverse(here), name.chars().count());
            (order, name, item)
        })
        .collect();
    rows.sort_by_key(|row| row.0);
    let mut seen = HashSet::new();
    let mut codes = HashSet::new();
    rows.retain(|(_, name, item)| {
        let macros = item.macros();
        let facts = [macros.kcal, macros.protein, macros.carbs, macros.fat]
            .map(|amount| amount.map(|n| n.round() as i64));
        let brand = plain(item.food.brand.split(',').next().unwrap_or_default());
        !codes.contains(&item.gtin)
            && seen.insert((name.clone(), brand, facts))
            && codes.insert(item.gtin.clone())
    });
    rows.into_iter().map(|row| row.2).collect()
}

/// The country in a locale such as "en-CA" or "fr_FR.UTF-8", as the library
/// spells it.
pub fn region(locale: &str) -> Option<String> {
    let locale = locale.split(['.', '@']).next()?;
    let country = locale
        .split(['-', '_'])
        .skip(1)
        .find(|part| part.len() == 2 && part.bytes().all(|letter| letter.is_ascii_alphabetic()))?;
    let country = country.to_ascii_uppercase();
    Some(if country == "GB" {
        "UK".into()
    } else {
        country
    })
}

/// Where this computer's settings say it is.
pub fn local_region() -> Option<String> {
    let set = |name: &&str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(set)?;
    region(&locale)
}

#[cfg(test)]
pub(crate) fn sample(gtin: &str, name: &str, brand: &str, kcal: f64) -> Packaged {
    let nutrients = [
        (ENERGY_KCAL, kcal),
        (PROTEIN, 10.0),
        (TOTAL_FAT, 2.0),
        (CARBOHYDRATE, 4.0),
    ];
    Packaged {
        gtin: gtin.into(),
        food: Product {
            name: name.into(),
            brand: brand.into(),
            nutrients: nutrients.into(),
            per: Unit::G,
            serving: None,
        },
        country: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_all_that_is_left_of_a_search() {
        for (typed, kept) in [
            ("  Example, BAR & \"NOT\" ", "example bar not"),
            ("Crème brûlée", "crème brûlée"),
            ("cre\u{300}me", "cre\u{300}me"),
            ("brands:lidl OR (oat*)", "brands lidl or oat"),
            ("ben & jerry's 2%", "ben jerry s 2"),
            ("%% \u{202e}\n", ""),
            ("牛乳 1L", "牛乳 1l"),
        ] {
            assert_eq!(words(typed), kept);
        }
        assert_eq!(
            plain("Ben & Jerry’s Crème-Brûlée"),
            "ben jerrys creme brulee"
        );
    }

    #[test]
    fn packaged_foods_follow_the_matches_named_for_the_words() {
        let lead = |query: &str, foods: &[(i64, &str)]| lead(query, foods.iter().copied());
        let cheddar = [
            (1, "Cheese, cheddar"),
            (2, "Cheese, cheddar, reduced fat"),
            (3, "Cheddar cheese, fat free"),
        ];
        assert_eq!(lead("cheddar", &cheddar), 3);
        let spread = [
            (1, "Cookie, with chocolate hazelnut spread"),
            (2, "Hazelnut spread (chocolate)"),
            (3, "Pastry, filled"),
        ];
        assert_eq!(lead("hazelnuts", &spread), 2);
        assert_eq!(
            lead("oreo", &[(1, "Cookies, sandwich"), (2, "Ice cream")]),
            0
        );
        // The user's own food always comes first.
        assert_eq!(lead("oreo", &[(-3, "My dessert"), (2, "Ice cream")]), 1);
        let many: Vec<_> = (1..20).map(|id| (id, "Apple")).collect();
        assert_eq!(lead("apple", &many), LEAD);
        assert_eq!(lead("apple", &[]), 0);
    }

    #[test]
    fn close_names_come_first_and_one_product_is_listed_once() {
        let mut foods = vec![
            sample("1", "Granola with skyr", "Lizi’s", 400.0),
            sample("2", "Skyr nature", "Isey, Danone", 60.0),
            sample("3", "Skyr", "Arla", 61.0),
            sample("4", "Skyr", "Yoplait", 62.0),
            sample("5", "Skyr Nature", "Isey", 60.2),
            sample("4", "Skyr again", "Yoplait", 80.0),
            sample("6", "Yaourt", "Skyr", 70.0),
        ];
        foods[3].country = Some("CA".into());
        let codes = |region: Option<&str>| -> Vec<String> {
            let ranked = rank("Skyr", region, foods.clone());
            ranked.into_iter().map(|item| item.gtin).collect()
        };
        assert_eq!(codes(None), ["3", "4", "6", "2", "1"]);
        assert_eq!(codes(Some("CA")), ["4", "3", "6", "2", "1"]);
        // The brand can be typed before or after the name.
        for query in ["arla skyr", "skyr arla", "Árla skyr"] {
            assert_eq!(rank(query, None, foods.clone())[0].gtin, "3", "{query}");
        }
    }

    #[test]
    fn regions_are_read_from_locales() {
        for (locale, expected) in [
            ("en_CA.UTF-8", Some("CA")),
            ("en-GB", Some("UK")),
            ("zh-Hant-tw", Some("TW")),
            ("C.UTF-8", None),
            ("fr", None),
            ("", None),
        ] {
            assert_eq!(region(locale).as_deref(), expected, "{locale}");
        }
    }

    #[test]
    fn a_label_offers_its_serving() {
        let mut bar = sample("1", "Bar", "", 350.0);
        assert_eq!(bar.portion(), ("100 g".into(), 100.0));
        bar.food.serving = Some(55.0);
        assert_eq!(bar.portion(), ("serving".into(), 55.0));
        bar.food.per = Unit::Ml;
        assert_eq!(bar.portion(), ("55 ml".into(), 55.0));
        bar.food.serving = None;
        assert_eq!(bar.portion(), ("100 ml".into(), 100.0));
        assert_eq!(bar.hit()["default_portion"]["gram_weight"], 100.0);
        assert_eq!(bar.hit()["nutrients"]["1008"], 350.0);
    }
}
