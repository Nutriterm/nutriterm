use std::collections::HashMap;

/// Cronometer column header → USDA NID (as string). Includes macros,
/// fat breakdown, carb breakdown, vitamins, minerals, water, alcohol,
/// caffeine, and all 18 amino acids Cronometer exports.
pub fn cronometer_column_to_nid() -> HashMap<&'static str, &'static str> {
    let pairs: &[(&str, &str)] = &[
        // Macros
        ("Energy (kcal)", "1008"),
        ("Protein (g)", "1003"),
        ("Carbs (g)", "1005"),
        ("Fat (g)", "1004"),
        // Fat breakdown
        ("Saturated (g)", "1258"),
        ("Monounsaturated (g)", "1292"),
        ("Polyunsaturated (g)", "1293"),
        ("Trans-Fats (g)", "1257"),
        ("Cholesterol (mg)", "1253"),
        ("ALA (g)", "1270"),
        ("DHA (g)", "1272"),
        ("EPA (g)", "1278"),
        ("LA (g)", "1269"),
        // Carb breakdown
        ("Fiber (g)", "1079"),
        ("Insoluble Fiber (g)", "1084"),
        ("Soluble Fiber (g)", "1082"),
        ("Sugars (g)", "2000"),
        ("Added Sugars (g)", "1235"),
        ("Starch (g)", "1009"),
        ("Sucrose (g)", "1010"),
        ("Glucose (g)", "1011"),
        ("Fructose (g)", "1012"),
        ("Lactose (g)", "1013"),
        // Vitamins
        ("Vitamin A (µg)", "1106"),
        ("Vitamin C (mg)", "1162"),
        ("Vitamin D (IU)", "1114"),
        ("Vitamin D (µg)", "1114"),
        ("Vitamin D (mcg)", "1114"),
        ("Vitamin D (μg)", "1114"),
        ("Vitamin D (ug)", "1114"),
        ("Vitamin E (mg)", "1109"),
        ("Vitamin K (µg)", "1185"),
        ("B1 (Thiamine) (mg)", "1165"),
        ("B2 (Riboflavin) (mg)", "1166"),
        ("B3 (Niacin) (mg)", "1167"),
        ("B5 (Pantothenic Acid) (mg)", "1170"),
        ("B6 (Pyridoxine) (mg)", "1175"),
        ("B12 (Cobalamin) (µg)", "1178"),
        ("Folate (µg)", "1177"),
        ("Choline (mg)", "1180"),
        ("Retinol (µg)", "1105"),
        ("Beta-carotene (µg)", "1107"),
        ("Alpha-carotene (µg)", "1108"),
        ("Lycopene (µg)", "1122"),
        ("Lutein+Zeaxanthin (µg)", "1123"),
        ("Biotin (µg)", "1176"),
        // Minerals
        ("Calcium (mg)", "1087"),
        ("Iron (mg)", "1089"),
        ("Magnesium (mg)", "1090"),
        ("Phosphorus (mg)", "1091"),
        ("Potassium (mg)", "1092"),
        ("Sodium (mg)", "1093"),
        ("Zinc (mg)", "1095"),
        ("Copper (mg)", "1098"),
        ("Manganese (mg)", "1101"),
        ("Selenium (µg)", "1103"),
        ("Iodine (µg)", "1100"),
        // Other
        ("Water (g)", "1051"),
        ("Alcohol (g)", "1018"),
        ("Caffeine (mg)", "1057"),
        // Essential amino acids
        ("Histidine (g)", "1221"),
        ("Isoleucine (g)", "1212"),
        ("Leucine (g)", "1213"),
        ("Lysine (g)", "1214"),
        ("Methionine (g)", "1215"),
        ("Phenylalanine (g)", "1217"),
        ("Threonine (g)", "1211"),
        ("Tryptophan (g)", "1210"),
        ("Valine (g)", "1219"),
        // Non-essential amino acids
        ("Alanine (g)", "1222"),
        ("Arginine (g)", "1220"),
        ("Aspartic acid (g)", "1223"),
        ("Glutamic acid (g)", "1224"),
        ("Glycine (g)", "1225"),
        ("Proline (g)", "1226"),
        ("Serine (g)", "1227"),
        ("Tyrosine (g)", "1218"),
    ];
    pairs.iter().copied().collect()
}

/// MFP Nutrition-Summary column header → USDA NID. Headers without
/// units in the source assume modern-export defaults.
pub fn mfp_column_to_nid() -> HashMap<&'static str, &'static str> {
    let pairs: &[(&str, &str)] = &[
        ("Calories", "1008"),
        ("Fat (g)", "1004"),
        ("Saturated Fat", "1258"),
        ("Polyunsaturated Fat", "1293"),
        ("Monounsaturated Fat", "1292"),
        ("Trans Fat", "1257"),
        ("Cholesterol", "1253"),
        ("Sodium (mg)", "1093"),
        ("Potassium", "1092"),
        ("Carbohydrates (g)", "1005"),
        ("Fiber", "1079"),
        ("Sugar", "2000"),
        ("Protein (g)", "1003"),
        ("Vitamin A", "1106"),
        ("Vitamin C", "1162"),
        ("Calcium", "1087"),
        ("Iron", "1089"),
    ];
    pairs.iter().copied().collect()
}

pub const LBS_TO_KG: f64 = 0.45359237;

pub fn lbs_to_kg(lbs: f64) -> f64 {
    (lbs * LBS_TO_KG * 100.0).round() / 100.0
}
