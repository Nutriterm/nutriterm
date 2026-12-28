// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
// nutrition.rs — Nutrient definitions, RDA targets, BMR/TDEE calculations, and display groupings.

// ---------------------------------------------------------------------------
// USDA Nutrient ID constants
// ---------------------------------------------------------------------------

pub const ENERGY_KCAL: i64 = 1008;
pub const PROTEIN: i64 = 1003;
pub const TOTAL_FAT: i64 = 1004;
pub const CARBOHYDRATE: i64 = 1005;
pub const FIBER: i64 = 1079;
pub const SUGAR: i64 = 2000;
pub const SATURATED_FAT: i64 = 1258;
pub const MONOUNSATURATED_FAT: i64 = 1292;
pub const POLYUNSATURATED_FAT: i64 = 1293;
pub const TRANS_FAT: i64 = 1257;
pub const CHOLESTEROL: i64 = 1253;
pub const VITAMIN_A: i64 = 1106;
pub const VITAMIN_C: i64 = 1162;
pub const VITAMIN_D: i64 = 1114;
pub const VITAMIN_E: i64 = 1109;
pub const VITAMIN_K: i64 = 1185;
pub const THIAMIN: i64 = 1165;
pub const RIBOFLAVIN: i64 = 1166;
pub const NIACIN: i64 = 1167;
pub const PANTOTHENIC_ACID: i64 = 1170;
pub const VITAMIN_B6: i64 = 1175;
// FoodData Central distinguishes the basis for the folate target (DFE)
// from total folate by weight and from the form subject to an upper limit.
pub const FOLATE: i64 = 1190;
pub const TOTAL_FOLATE: i64 = 1177;
pub const FOLIC_ACID: i64 = 1186;
pub const VITAMIN_B12: i64 = 1178;
pub const CALCIUM: i64 = 1087;
pub const IRON: i64 = 1089;
pub const MAGNESIUM: i64 = 1090;
pub const PHOSPHORUS: i64 = 1091;
pub const POTASSIUM: i64 = 1092;
pub const SODIUM: i64 = 1093;
pub const ZINC: i64 = 1095;
pub const COPPER: i64 = 1098;
pub const MANGANESE: i64 = 1101;
pub const SELENIUM: i64 = 1103;
pub const IODINE: i64 = 1100;
pub const WATER: i64 = 1051;
/// Synthetic metric ID for the daily hydration tracker. Negative so it
/// never collides with USDA nutrient IDs. Uses `app_settings.water_target_ml`
/// so the normal RDA/UL editor + `get_effective_rda` flow can set a
/// customizable daily water target (stored in ml, no UL).
pub const WATER_METRIC_ID: i64 = -2;
/// Built-in default daily water target used when the user hasn't set a
/// custom value via the nutrient targets editor.
pub const DEFAULT_WATER_TARGET_ML: f64 = 2500.0;
pub const ALCOHOL: i64 = 1018;

// Carb breakdown
pub const STARCH: i64 = 1009;
pub const SUCROSE: i64 = 1010;
pub const GLUCOSE: i64 = 1011;
pub const FRUCTOSE: i64 = 1012;
pub const LACTOSE: i64 = 1013;
pub const FIBER_SOLUBLE: i64 = 1082;
pub const FIBER_INSOLUBLE: i64 = 1084;
pub const ADDED_SUGARS: i64 = 1235;

// Fat breakdown — Omega fatty acids
pub const EPA: i64 = 1278; // 20:5 n-3
pub const DHA: i64 = 1272; // 22:6 n-3
pub const ALA: i64 = 1404; // 18:3 n-3 (use PUFA 18:3 = 1270 as fallback)
pub const PUFA_18_3: i64 = 1270; // PUFA 18:3 (includes ALA)
pub const PUFA_18_2: i64 = 1269; // PUFA 18:2 (Omega-6, linoleic)
pub const MUFA_18_1: i64 = 1268; // MUFA 18:1 (Oleic)

// Additional vitamins
pub const CHOLINE: i64 = 1180;
pub const BIOTIN: i64 = 1176;
pub const BETA_CAROTENE: i64 = 1107;
pub const ALPHA_CAROTENE: i64 = 1108;
pub const LYCOPENE: i64 = 1122;
pub const LUTEIN_ZEAXANTHIN: i64 = 1123;
pub const RETINOL: i64 = 1105;

// Other
pub const CAFFEINE: i64 = 1057;
pub const THEOBROMINE: i64 = 1058;

// Essential amino acids
pub const TRYPTOPHAN: i64 = 1210;
pub const THREONINE: i64 = 1211;
pub const ISOLEUCINE: i64 = 1212;
pub const LEUCINE: i64 = 1213;
pub const LYSINE: i64 = 1214;
pub const METHIONINE: i64 = 1215;
pub const PHENYLALANINE: i64 = 1217;
pub const VALINE: i64 = 1219;
pub const HISTIDINE: i64 = 1221;

// Non-essential amino acids
pub const ALANINE: i64 = 1222;
pub const ARGININE: i64 = 1220;
pub const ASPARTIC_ACID: i64 = 1223;
pub const GLUTAMIC_ACID: i64 = 1224;
pub const GLYCINE: i64 = 1225;
pub const PROLINE: i64 = 1226;
pub const SERINE: i64 = 1227;
pub const TYROSINE: i64 = 1218;

/// The "key 4" macronutrient IDs referenced throughout the app.
pub const KEY_MACROS: [i64; 4] = [ENERGY_KCAL, PROTEIN, TOTAL_FAT, CARBOHYDRATE];

pub const ALL_TRACKED_NUTRIENTS: &[i64] = &[
    // Macros & energy
    ENERGY_KCAL,
    PROTEIN,
    TOTAL_FAT,
    CARBOHYDRATE,
    FIBER,
    SUGAR,
    ADDED_SUGARS,
    SATURATED_FAT,
    MONOUNSATURATED_FAT,
    POLYUNSATURATED_FAT,
    TRANS_FAT,
    CHOLESTEROL,
    // Hydration / "other"
    WATER,
    ALCOHOL,
    CAFFEINE,
    THEOBROMINE,
    // Minerals
    SODIUM,
    POTASSIUM,
    CALCIUM,
    IRON,
    MAGNESIUM,
    PHOSPHORUS,
    ZINC,
    COPPER,
    MANGANESE,
    SELENIUM,
    IODINE,
    // Vitamins
    VITAMIN_A,
    VITAMIN_C,
    VITAMIN_D,
    VITAMIN_E,
    VITAMIN_K,
    THIAMIN,
    RIBOFLAVIN,
    NIACIN,
    PANTOTHENIC_ACID,
    VITAMIN_B6,
    FOLATE,
    TOTAL_FOLATE,
    FOLIC_ACID,
    VITAMIN_B12,
    BIOTIN,
    CHOLINE,
    // Carotenoids & retinol
    BETA_CAROTENE,
    ALPHA_CAROTENE,
    LYCOPENE,
    LUTEIN_ZEAXANTHIN,
    RETINOL,
    // Fatty acids
    EPA,
    DHA,
    PUFA_18_3,
    PUFA_18_2,
    MUFA_18_1,
    // Carb breakdown
    STARCH,
    SUCROSE,
    GLUCOSE,
    FRUCTOSE,
    LACTOSE,
    FIBER_SOLUBLE,
    FIBER_INSOLUBLE,
    // Essential amino acids
    TRYPTOPHAN,
    THREONINE,
    ISOLEUCINE,
    LEUCINE,
    LYSINE,
    METHIONINE,
    PHENYLALANINE,
    VALINE,
    HISTIDINE,
    // Non-essential amino acids
    ALANINE,
    ARGININE,
    ASPARTIC_ACID,
    GLUTAMIC_ACID,
    GLYCINE,
    PROLINE,
    SERINE,
    TYROSINE,
];

/// Returns the friendly display name for a USDA nutrient ID, or `None` if unknown.
pub fn nutrient_name(nutrient_id: i64) -> Option<&'static str> {
    match nutrient_id {
        ENERGY_KCAL => Some("Calories"),
        PROTEIN => Some("Protein"),
        TOTAL_FAT => Some("Total Fat"),
        CARBOHYDRATE => Some("Carbohydrate"),
        FIBER => Some("Fiber"),
        SUGAR => Some("Sugar"),
        SATURATED_FAT => Some("Saturated Fat"),
        MONOUNSATURATED_FAT => Some("Monounsaturated Fat"),
        POLYUNSATURATED_FAT => Some("Polyunsaturated Fat"),
        TRANS_FAT => Some("Trans Fat"),
        CHOLESTEROL => Some("Cholesterol"),
        VITAMIN_A => Some("Vitamin A (RAE)"),
        VITAMIN_C => Some("Vitamin C"),
        VITAMIN_D => Some("Vitamin D"),
        VITAMIN_E => Some("Vitamin E"),
        VITAMIN_K => Some("Vitamin K"),
        THIAMIN => Some("Thiamin (B1)"),
        RIBOFLAVIN => Some("Riboflavin (B2)"),
        NIACIN => Some("Niacin (B3)"),
        PANTOTHENIC_ACID => Some("Pantothenic Acid (B5)"),
        VITAMIN_B6 => Some("Vitamin B6"),
        FOLATE => Some("Folate (DFE)"),
        TOTAL_FOLATE => Some("Folate, total"),
        FOLIC_ACID => Some("Folic acid"),
        VITAMIN_B12 => Some("Vitamin B12"),
        CALCIUM => Some("Calcium"),
        IRON => Some("Iron"),
        MAGNESIUM => Some("Magnesium"),
        PHOSPHORUS => Some("Phosphorus"),
        POTASSIUM => Some("Potassium"),
        SODIUM => Some("Sodium"),
        ZINC => Some("Zinc"),
        COPPER => Some("Copper"),
        MANGANESE => Some("Manganese"),
        SELENIUM => Some("Selenium"),
        IODINE => Some("Iodine"),
        WATER => Some("Water"),
        ALCOHOL => Some("Alcohol"),
        STARCH => Some("Starch"),
        SUCROSE => Some("Sucrose"),
        GLUCOSE => Some("Glucose"),
        FRUCTOSE => Some("Fructose"),
        LACTOSE => Some("Lactose"),
        FIBER_SOLUBLE => Some("Fiber (soluble)"),
        FIBER_INSOLUBLE => Some("Fiber (insoluble)"),
        ADDED_SUGARS => Some("Added Sugars"),
        EPA => Some("EPA (20:5 n-3)"),
        DHA => Some("DHA (22:6 n-3)"),
        PUFA_18_3 => Some("Alpha-Linolenic (18:3)"),
        PUFA_18_2 => Some("Linoleic (18:2)"),
        MUFA_18_1 => Some("Oleic (18:1)"),
        CHOLINE => Some("Choline"),
        BIOTIN => Some("Biotin (B7)"),
        BETA_CAROTENE => Some("Beta-Carotene"),
        ALPHA_CAROTENE => Some("Alpha-Carotene"),
        LYCOPENE => Some("Lycopene"),
        LUTEIN_ZEAXANTHIN => Some("Lutein + Zeaxanthin"),
        RETINOL => Some("Retinol"),
        CAFFEINE => Some("Caffeine"),
        THEOBROMINE => Some("Theobromine"),
        TRYPTOPHAN => Some("Tryptophan"),
        THREONINE => Some("Threonine"),
        ISOLEUCINE => Some("Isoleucine"),
        LEUCINE => Some("Leucine"),
        LYSINE => Some("Lysine"),
        METHIONINE => Some("Methionine"),
        PHENYLALANINE => Some("Phenylalanine"),
        VALINE => Some("Valine"),
        HISTIDINE => Some("Histidine"),
        ALANINE => Some("Alanine"),
        ARGININE => Some("Arginine"),
        ASPARTIC_ACID => Some("Aspartic Acid"),
        GLUTAMIC_ACID => Some("Glutamic Acid"),
        GLYCINE => Some("Glycine"),
        PROLINE => Some("Proline"),
        SERINE => Some("Serine"),
        TYROSINE => Some("Tyrosine"),
        _ => None,
    }
}

/// Short, machine-friendly alias for a USDA nutrient ID. Used in
/// `--json` output so AI agents can refer to nutrients by familiar
/// short names ("calories", "protein") instead of either USDA's
/// verbose names ("Carbohydrate, by difference") or numeric IDs.
/// Returns `None` for nutrients that don't have a well-known alias —
/// callers should fall back to the numeric `nutrient_id`.
pub fn nutrient_alias(nutrient_id: i64) -> Option<&'static str> {
    match nutrient_id {
        ENERGY_KCAL => Some("calories"),
        PROTEIN => Some("protein"),
        TOTAL_FAT => Some("fat"),
        CARBOHYDRATE => Some("carbs"),
        FIBER => Some("fiber"),
        SUGAR => Some("sugar"),
        ADDED_SUGARS => Some("added_sugar"),
        SATURATED_FAT => Some("saturated_fat"),
        MONOUNSATURATED_FAT => Some("monounsaturated_fat"),
        POLYUNSATURATED_FAT => Some("polyunsaturated_fat"),
        TRANS_FAT => Some("trans_fat"),
        CHOLESTEROL => Some("cholesterol"),
        SODIUM => Some("sodium"),
        POTASSIUM => Some("potassium"),
        CALCIUM => Some("calcium"),
        IRON => Some("iron"),
        MAGNESIUM => Some("magnesium"),
        PHOSPHORUS => Some("phosphorus"),
        ZINC => Some("zinc"),
        COPPER => Some("copper"),
        MANGANESE => Some("manganese"),
        SELENIUM => Some("selenium"),
        IODINE => Some("iodine"),
        VITAMIN_A => Some("vitamin_a"),
        VITAMIN_C => Some("vitamin_c"),
        VITAMIN_D => Some("vitamin_d"),
        VITAMIN_E => Some("vitamin_e"),
        VITAMIN_K => Some("vitamin_k"),
        THIAMIN => Some("thiamin"),
        RIBOFLAVIN => Some("riboflavin"),
        NIACIN => Some("niacin"),
        PANTOTHENIC_ACID => Some("pantothenic_acid"),
        VITAMIN_B6 => Some("vitamin_b6"),
        FOLATE => Some("folate"),
        TOTAL_FOLATE => Some("folate_total"),
        FOLIC_ACID => Some("folic_acid"),
        VITAMIN_B12 => Some("vitamin_b12"),
        BIOTIN => Some("biotin"),
        CHOLINE => Some("choline"),
        BETA_CAROTENE => Some("beta_carotene"),
        ALPHA_CAROTENE => Some("alpha_carotene"),
        LYCOPENE => Some("lycopene"),
        LUTEIN_ZEAXANTHIN => Some("lutein_zeaxanthin"),
        RETINOL => Some("retinol"),
        WATER => Some("water"),
        ALCOHOL => Some("alcohol"),
        CAFFEINE => Some("caffeine"),
        THEOBROMINE => Some("theobromine"),
        EPA => Some("epa"),
        DHA => Some("dha"),
        PUFA_18_3 => Some("ala"),
        PUFA_18_2 => Some("linoleic_acid"),
        MUFA_18_1 => Some("oleic_acid"),
        STARCH => Some("starch"),
        SUCROSE => Some("sucrose"),
        GLUCOSE => Some("glucose"),
        FRUCTOSE => Some("fructose"),
        LACTOSE => Some("lactose"),
        FIBER_SOLUBLE => Some("fiber_soluble"),
        FIBER_INSOLUBLE => Some("fiber_insoluble"),
        _ => None,
    }
}

/// Returns the unit string for a USDA nutrient ID.
pub fn nutrient_unit(nutrient_id: i64) -> &'static str {
    match nutrient_id {
        ENERGY_KCAL => "kcal",
        PROTEIN | TOTAL_FAT | CARBOHYDRATE | FIBER | SUGAR | ADDED_SUGARS | SATURATED_FAT
        | MONOUNSATURATED_FAT | POLYUNSATURATED_FAT | TRANS_FAT | WATER | ALCOHOL => "g",
        CHOLESTEROL | VITAMIN_C | VITAMIN_E | THIAMIN | RIBOFLAVIN | NIACIN | PANTOTHENIC_ACID
        | VITAMIN_B6 | CALCIUM | IRON | MAGNESIUM | PHOSPHORUS | POTASSIUM | SODIUM | ZINC
        | COPPER | MANGANESE | CHOLINE | CAFFEINE | THEOBROMINE => "mg",
        VITAMIN_A | VITAMIN_D | VITAMIN_K | FOLATE | TOTAL_FOLATE | FOLIC_ACID | VITAMIN_B12
        | SELENIUM | IODINE | BIOTIN | BETA_CAROTENE | ALPHA_CAROTENE | LYCOPENE
        | LUTEIN_ZEAXANTHIN | RETINOL => "mcg",
        TRYPTOPHAN | THREONINE | ISOLEUCINE | LEUCINE | LYSINE | METHIONINE | PHENYLALANINE
        | VALINE | HISTIDINE | ALANINE | ARGININE | ASPARTIC_ACID | GLUTAMIC_ACID | GLYCINE
        | PROLINE | SERINE | TYROSINE | STARCH | SUCROSE | GLUCOSE | FRUCTOSE | LACTOSE | EPA
        | DHA | PUFA_18_3 | PUFA_18_2 | MUFA_18_1 | FIBER_SOLUBLE | FIBER_INSOLUBLE => "g",
        _ => "",
    }
}

/// Educational description of a nutrient.
pub fn nutrient_description(nutrient_id: i64) -> &'static str {
    match nutrient_id {
        ENERGY_KCAL => "Total energy from food. Your body uses calories for all functions — breathing, movement, digestion, and brain activity. Basal metabolic rate (BMR) accounts for 60-75% of daily expenditure. Excess calories are stored as fat; a deficit of ~3,500 kcal roughly equals one pound of body weight change.",
        PROTEIN => "Builds and repairs muscle, skin, enzymes, and hormones. Made of amino acids, 9 of which are essential from diet. Aim for 0.8g/kg body weight minimum, or 1.2-2.0g/kg if active or building muscle. Higher protein intake also increases satiety, helping with appetite control.",
        TOTAL_FAT => "Concentrated energy source at 9 cal/g (vs 4 for carbs/protein). Needed for hormone production, cell membranes, and absorption of fat-soluble vitamins A, D, E, and K. Aim for 20-35% of total calories. Prioritize unsaturated fats from fish, nuts, avocado, and olive oil.",
        CARBOHYDRATE => "Your body's preferred energy source at 4 cal/g. Broken down into glucose to fuel muscles, brain, and organs. The brain alone uses ~120g/day. Choose complex carbs (whole grains, legumes, vegetables) over refined for sustained energy and better blood sugar control.",
        FIBER => "Indigestible plant matter that feeds beneficial gut bacteria, slows digestion, and helps regulate blood sugar and cholesterol. Most adults need 25-38g/day but average only ~15g. Soluble fiber (oats, beans) lowers cholesterol; insoluble fiber (whole grains, vegetables) promotes regularity.",
        SUGAR => "Simple carbohydrates that digest quickly. Naturally present in fruit (fructose) and dairy (lactose), or added during processing. The WHO recommends limiting added sugars to <10% of calories (~50g on a 2,000 cal diet). Check labels — added sugars hide in sauces, breads, and drinks.",
        ADDED_SUGARS => "Sugars added to foods during processing — distinct from sugars naturally present in fruit or milk. The WHO recommends under 10% of daily calories (~50g on a 2,000-cal diet); the AHA suggests 25g for women, 36g for men. Required on US Nutrition Facts labels since 2020. Hidden in sauces, breads, yogurts, and drinks.",
        SATURATED_FAT => "Solid at room temperature. Found in meat, dairy, butter, and coconut oil. The AHA recommends <10% of calories from saturated fat. High intake is linked to elevated LDL cholesterol and cardiovascular risk, though the relationship is more nuanced than once believed.",
        MONOUNSATURATED_FAT => "Heart-healthy fat found in olive oil, avocados, nuts, and seeds. A cornerstone of the Mediterranean diet. May help reduce LDL cholesterol while maintaining HDL. Replacing saturated fat with monounsaturated fat is associated with lower cardiovascular risk.",
        POLYUNSATURATED_FAT => "Essential fats your body can't synthesize. Includes omega-3 (anti-inflammatory, brain health) and omega-6 (cell structure, immune function). Found in fatty fish, flaxseed, walnuts, and vegetable oils. Modern diets often have too much omega-6 relative to omega-3.",
        TRANS_FAT => "Artificially created by hydrogenating vegetable oils. Raises LDL ('bad') cholesterol and lowers HDL ('good') cholesterol — the worst combination for heart health. Banned in many countries. Check labels for 'partially hydrogenated oils.' Best avoided entirely.",
        CHOLESTEROL => "Waxy substance used to build cell membranes, hormones, and bile acids. Your liver produces ~1,000mg/day. Dietary cholesterol (eggs, shellfish) has less impact on blood levels than once thought. Saturated and trans fats have a stronger effect on blood cholesterol.",
        VITAMIN_A => "Vitamin A activity includes retinol and provitamin A carotenoids. The intake target uses retinol activity equivalents (RAE). See Retinol for the upper limit on preformed vitamin A.",
        VITAMIN_C => "Powerful antioxidant that supports immune function, collagen synthesis, and iron absorption. Found in citrus, peppers, strawberries, and broccoli. Deficiency causes scurvy (rare today). Needs increase with smoking, stress, and illness. Water-soluble — excess is excreted, not stored.",
        VITAMIN_D => "The sunshine vitamin. Critical for calcium absorption, bone mineralization, immune function, and mood regulation. Your skin makes it from UVB sunlight, but deficiency is very common, especially in northern latitudes. Few foods contain it naturally — fatty fish, egg yolks, and fortified foods are best sources.",
        VITAMIN_E => "Fat-soluble antioxidant that protects cell membranes from oxidative damage. Important for immune function and skin health. Found in nuts (especially almonds), sunflower seeds, vegetable oils, and spinach. Deficiency is rare but can cause nerve damage. Best absorbed with dietary fat.",
        VITAMIN_K => "Essential for blood clotting and bone metabolism. K1 (phylloquinone) from leafy greens like kale and spinach; K2 (menaquinone) from fermented foods, cheese, and gut bacteria. Deficiency causes impaired clotting. People on blood thinners should maintain consistent intake.",
        THIAMIN => "Vitamin B1. Converts carbohydrates to energy and supports nerve function. Found in whole grains, pork, legumes, and fortified cereals. Deficiency causes beriberi (nerve/heart damage) and is common in heavy alcohol use. Needs increase with high carbohydrate intake.",
        RIBOFLAVIN => "Vitamin B2. Key player in energy metabolism — helps convert food to ATP. Supports cell growth, skin health, and vision. Found in dairy, eggs, lean meats, and leafy greens. Deficiency causes cracked lips, sore throat, and light sensitivity. Destroyed by UV light.",
        NIACIN => "Vitamin B3. Supports energy metabolism, DNA repair, and skin health. Found in meat, fish, poultry, and fortified grains. The body can also make it from tryptophan. Severe deficiency causes pellagra (dermatitis, diarrhea, dementia). High-dose supplements can cause flushing.",
        PANTOTHENIC_ACID => "Vitamin B5. Component of coenzyme A, which is crucial for fatty acid synthesis and energy metabolism. Found in virtually all foods — the name means 'from everywhere' in Greek. Deficiency is extremely rare. Richest sources include liver, sunflower seeds, and avocado.",
        VITAMIN_B6 => "Supports over 100 enzyme reactions, primarily in protein metabolism. Important for brain development, immune function, and hemoglobin production. Found in poultry, fish, potatoes, and bananas. Needs increase with higher protein intake. Excess from supplements can cause nerve damage.",
        FOLATE => "Vitamin B9. The intake target uses dietary folate equivalents (DFE), which account for differences in absorption. See Folic acid for the upper limit.",
        TOTAL_FOLATE => "The total folate reported on the food record, before any adjustment to dietary folate equivalents (DFE).",
        FOLIC_ACID => "Folic acid is used in fortified foods and supplements. Naturally occurring food folate does not count toward this upper limit. Other supplemental forms may be missing from this total.",
        VITAMIN_B12 => "Needed for nerve function, red blood cell formation, and DNA synthesis. Found only in animal products (meat, fish, dairy, eggs) and fortified foods. Deficiency causes megaloblastic anemia and nerve damage. Common in vegans and older adults with reduced absorption.",
        CALCIUM => "Most abundant mineral in the body — 99% is in bones and teeth. Also enables muscle contraction, nerve signaling, and blood clotting. Adults need 1,000-1,200mg/day. Dairy is the richest source; also found in fortified plant milks, tofu, and leafy greens. Vitamin D is required for absorption.",
        IRON => "Carries oxygen in blood via hemoglobin and in muscles via myoglobin. Heme iron (meat, fish) absorbs 2-3x better than non-heme iron (plants, fortified foods). Vitamin C enhances absorption. Deficiency is the most common nutritional deficiency worldwide, causing anemia and fatigue.",
        MAGNESIUM => "Involved in 300+ enzyme reactions including energy production, muscle/nerve function, blood sugar control, and bone health. Found in nuts, seeds, leafy greens, and whole grains. Many adults are mildly deficient. Symptoms include cramps, fatigue, and poor sleep.",
        PHOSPHORUS => "Works with calcium for bone and teeth strength — 85% is stored there. Also key in energy production (ATP), DNA/RNA structure, and acid-base balance. Found in dairy, meat, fish, and whole grains. Deficiency is rare since it's abundant in foods.",
        POTASSIUM => "Major electrolyte that regulates fluid balance, nerve signals, and muscle contractions including heartbeat. The adequate intake is 2,600-3,400mg/day — most people fall short. Found in bananas, potatoes, beans, and leafy greens. High intake may help lower blood pressure.",
        SODIUM => "Essential electrolyte for fluid balance, nerve impulses, and muscle function. However, most people consume 2-3x the recommended limit of 2,300mg/day, mostly from processed and restaurant foods. Excess intake is strongly linked to high blood pressure and cardiovascular disease.",
        ZINC => "Supports immune function, wound healing, taste/smell, protein synthesis, and cell division. Found in meat, shellfish (especially oysters), legumes, and seeds. Deficiency impairs immune response and slows wound healing. Vegetarians may need up to 50% more due to lower bioavailability.",
        COPPER => "Trace mineral essential for iron metabolism, connective tissue formation, and antioxidant defense (via superoxide dismutase). Found in shellfish, nuts, seeds, organ meats, and dark chocolate. Works closely with iron — deficiency can mimic iron-deficiency anemia.",
        MANGANESE => "Trace mineral involved in bone formation, blood clotting, metabolism, and antioxidant defense. Found in whole grains, nuts, tea, legumes, and pineapple. Deficiency is very rare. Excess from contaminated water (not food) can cause neurological issues.",
        SELENIUM => "Antioxidant trace mineral critical for thyroid hormone metabolism, DNA synthesis, and reproductive health. Just 1-2 Brazil nuts provides a full day's needs. Also found in seafood, meat, and eggs. Soil content varies by region, affecting food levels.",
        IODINE => "Trace mineral essential for thyroid hormone production, which regulates metabolism, growth, and brain development. Deficiency during pregnancy is the leading preventable cause of intellectual disability worldwide. Found in iodized salt, seaweed, seafood, dairy, and eggs. Most people meet needs through iodized salt.",
        BIOTIN => "Vitamin B7. Coenzyme for fat, carbohydrate, and protein metabolism. Important for healthy hair, skin, and nails — though supplements rarely help unless you're deficient. Found in eggs, liver, nuts, seeds, and salmon. Raw egg whites contain avidin, which blocks absorption. True deficiency is very rare.",
        WATER => "Essential for every body function. Makes up 60% of body weight. Regulates temperature, transports nutrients, cushions organs, and removes waste. Needs vary but ~2.7-3.7L/day from all sources (food + drinks) is typical. Thirst is a late indicator — drink consistently throughout the day.",
        ALCOHOL => "Provides 7 calories per gram but no essential nutrients. Metabolized primarily by the liver at a fixed rate (~1 drink/hour). Even moderate intake affects sleep quality, recovery, and nutrient absorption. The latest research suggests no amount is truly 'safe' for health.",
        CAFFEINE => "Stimulant that blocks adenosine receptors, reducing drowsiness and improving focus. Found in coffee, tea, chocolate, and energy drinks. Half-life is 3-7 hours. Up to 400mg/day is generally safe for adults. Can improve exercise performance but may disrupt sleep if consumed late.",
        CHOLINE => "Essential nutrient for liver function, brain development, nerve signaling, and fat transport. Often grouped with B vitamins. Found in eggs (1 egg = 25% of needs), liver, meat, and soybeans. Many adults don't meet the adequate intake. Important during pregnancy for fetal brain development.",
        BETA_CAROTENE => "Orange plant pigment and the most important provitamin A carotenoid — your body converts it to vitamin A as needed, preventing toxicity. Powerful antioxidant. Found in carrots, sweet potatoes, pumpkin, cantaloupe, and dark leafy greens. Absorption increases when cooked with fat.",
        ALPHA_CAROTENE => "Carotenoid that converts to vitamin A at about half the rate of beta-carotene. Antioxidant associated with reduced risk of chronic disease in population studies. Found in carrots, pumpkin, winter squash, and green beans.",
        LYCOPENE => "Red pigment and potent antioxidant. Unlike other carotenoids, it is NOT converted to vitamin A. Associated with prostate health and cardiovascular benefits. Found in tomatoes (especially cooked/processed), watermelon, and pink grapefruit. Absorption increases dramatically with cooking and fat.",
        LUTEIN_ZEAXANTHIN => "Carotenoids that accumulate in the retina, forming macular pigment that protects eyes from harmful blue light and oxidative damage. Associated with reduced risk of age-related macular degeneration. Found in kale, spinach, egg yolks, and corn. Best absorbed with dietary fat.",
        RETINOL => "Preformed vitamin A from animal sources — directly usable by the body without conversion. Essential for vision (especially in low light), immune function, and skin cell turnover. Found in liver, dairy, fish, and eggs. Unlike beta-carotene, excess retinol from supplements can be toxic.",
        THEOBROMINE => "Mild stimulant chemically related to caffeine, with about 1/10th the potency. Has a longer duration and gentler effect. Also a mild vasodilator and diuretic. Found primarily in cocoa and chocolate — dark chocolate has the highest concentration.",
        // Fatty acids
        EPA => "Eicosapentaenoic acid — an omega-3 fatty acid with potent anti-inflammatory effects. Supports cardiovascular health by reducing triglycerides and blood pressure. Found in fatty fish (salmon, mackerel, sardines) and algae supplements. The body can convert ALA to EPA, but inefficiently (<10%).",
        DHA => "Docosahexaenoic acid — an omega-3 fatty acid critical for brain structure (makes up 40% of brain polyunsaturated fats) and retinal function. Essential during pregnancy and infancy for neural development. Found in fatty fish and algae. The body converts ALA to DHA very poorly (<5%).",
        PUFA_18_3 => "Alpha-linolenic acid (ALA) — an essential omega-3 your body cannot make. The plant-based omega-3 found in flaxseed, chia seeds, hemp seeds, and walnuts. Your body can convert ALA to EPA and DHA, but the conversion rate is very low (2-10%). Important for cell membranes and inflammation regulation.",
        PUFA_18_2 => "Linoleic acid — an essential omega-6 fatty acid your body cannot make. The most consumed polyunsaturated fat in Western diets. Found in vegetable oils (soybean, corn, sunflower), nuts, and seeds. Important for skin barrier function and cell structure. Some researchers suggest modern diets have too much relative to omega-3.",
        MUFA_18_1 => "Oleic acid — the primary monounsaturated fat in olive oil, comprising 55-83% of extra virgin olive oil. A cornerstone of the Mediterranean diet, associated with reduced cardiovascular disease, better insulin sensitivity, and lower inflammation. Also found in avocados, almonds, and macadamia nuts.",
        // Carb breakdown
        STARCH => "Complex carbohydrate made of long glucose chains. Found in grains, potatoes, legumes, and root vegetables. Digests more slowly than simple sugars, providing sustained energy. Resistant starch (in cooled potatoes, green bananas) acts like fiber and feeds beneficial gut bacteria.",
        SUCROSE => "Table sugar — a disaccharide of glucose + fructose. Found naturally in sugar cane, sugar beets, fruits, and some vegetables. During digestion, it's split into its two components. The WHO recommends limiting added sugars (including sucrose) to less than 10% of daily calories.",
        GLUCOSE => "The body's primary fuel and the form of sugar measured in blood. Your brain uses ~120g/day. Found in fruits, honey, and produced from digesting all carbohydrates. Blood glucose is tightly regulated by insulin and glucagon. Sustained high levels lead to insulin resistance over time.",
        FRUCTOSE => "Fruit sugar — metabolized primarily by the liver, unlike glucose which all cells can use. Found naturally in fruit and honey. In whole fruit, fiber slows absorption. High intake from added sugars (HFCS, table sugar) can contribute to fatty liver, insulin resistance, and elevated triglycerides.",
        LACTOSE => "Milk sugar — a disaccharide of glucose + galactose. The primary carbohydrate in mammalian milk. Requires the enzyme lactase to digest. About 65% of adults worldwide have reduced lactase production after childhood (lactose intolerance), most commonly in East Asian, West African, and Mediterranean populations.",
        FIBER_SOLUBLE => "Dissolves in water to form a viscous gel. Slows gastric emptying, improves blood sugar control, and lowers LDL cholesterol by binding bile acids. Found in oats, barley, beans, lentils, apples, and citrus. Fermented by gut bacteria to produce beneficial short-chain fatty acids.",
        FIBER_INSOLUBLE => "Does not dissolve in water. Adds bulk to stool, speeds transit through the gut, and promotes regularity. Found in whole wheat, bran, nuts, vegetables, and the skins of fruits. Less fermented by gut bacteria than soluble fiber. Helps prevent constipation and may reduce diverticular disease risk.",
        // Essential amino acids
        TRYPTOPHAN => "Essential amino acid and precursor to serotonin (mood, sleep regulation) and melatonin (circadian rhythm). Also converted to niacin (B3). Found in turkey, chicken, dairy, eggs, nuts, and seeds. Despite the myth, turkey doesn't cause more drowsiness than other protein sources — carb-heavy meals do.",
        THREONINE => "Essential amino acid important for collagen, elastin, tooth enamel, and immune antibodies (immunoglobulins). Also supports fat metabolism in the liver and gut barrier integrity. Found in meat, dairy, eggs, and some grains. One of the first limiting amino acids in wheat-based diets.",
        ISOLEUCINE => "One of three branched-chain amino acids (BCAAs). Supports muscle recovery, energy production during exercise, and immune function. Also involved in hemoglobin synthesis and blood sugar regulation. Found in meat, fish, dairy, eggs, and legumes.",
        LEUCINE => "The most anabolic of the three BCAAs and the primary trigger for muscle protein synthesis via the mTOR pathway. Critical for muscle building and recovery. Found in meat, dairy (especially whey), eggs, and soybeans. ~2-3g per meal is the threshold to maximally stimulate muscle synthesis.",
        LYSINE => "Essential amino acid critical for collagen synthesis, calcium absorption, immune function, and carnitine production (fat transport). Often the limiting amino acid in grain-based diets. Found abundantly in meat, fish, dairy, and eggs. Vegans should combine grains with legumes for completeness.",
        METHIONINE => "Sulfur-containing essential amino acid. Precursor to cysteine, taurine, and S-adenosylmethionine (SAMe) — a key methyl donor for DNA, proteins, and neurotransmitters. Important for detoxification and antioxidant defense. Found in eggs, meat, fish, and Brazil nuts.",
        PHENYLALANINE => "Essential amino acid and precursor to tyrosine, which in turn produces dopamine, norepinephrine, adrenaline, and melanin. Found in most protein-rich foods. People with phenylketonuria (PKU) cannot metabolize it and must strictly limit intake — hence the warning on aspartame-containing products.",
        VALINE => "One of three branched-chain amino acids (BCAAs). Supports muscle growth, tissue repair, and energy production. Competes with tryptophan for brain uptake, which may influence mood and fatigue. Found in meat, dairy, soy, mushrooms, and peanuts.",
        HISTIDINE => "Essential amino acid and precursor to histamine (immune response, gastric acid, neurotransmission). Also a component of hemoglobin and carnosine (muscle buffer). Found in meat, fish, dairy, and whole grains. Important for growth and tissue repair, especially in children.",
        // Non-essential amino acids
        ALANINE => "Non-essential amino acid your body can produce. Major player in the glucose-alanine cycle — muscles release alanine during exercise, which the liver converts to glucose for energy. Also supports immune function. Found in meat, poultry, fish, eggs, and dairy.",
        ARGININE => "Conditionally essential — your body makes it, but needs increase during stress, illness, or growth. Precursor to nitric oxide, which dilates blood vessels and improves blood flow. Supports wound healing and immune function. Found in nuts, seeds, meat, and legumes.",
        ASPARTIC_ACID => "Non-essential amino acid involved in the urea cycle (ammonia detoxification), energy production via the citric acid cycle, and neurotransmission. Also used in biosynthesis of other amino acids. Found in meat, sprouted seeds, oat flakes, and asparagus.",
        GLUTAMIC_ACID => "Most abundant amino acid in the brain and a major excitatory neurotransmitter. Precursor to GABA (the brain's main inhibitory neurotransmitter). Responsible for umami (savory) flavor as MSG. Found in tomatoes, parmesan cheese, soy sauce, seaweed, and most protein-rich foods.",
        GLYCINE => "The simplest and smallest amino acid. Major component of collagen (~33%). Important for creatine synthesis, bile salt production, glutathione (antioxidant), and sleep quality. Research suggests 3g before bed may improve sleep. Found in bone broth, gelatin, meat, and fish skin.",
        PROLINE => "Non-essential amino acid and key component of collagen — critical for skin elasticity, joint health, and wound healing. Also supports gut lining integrity. Found in bone broth, gelatin, dairy, meat, and cabbage. Works synergistically with vitamin C for collagen synthesis.",
        SERINE => "Non-essential amino acid involved in brain function (precursor to phospholipids and neurotransmitters), immune response, and fat/fatty acid metabolism. Also important for muscle growth. Found in eggs, dairy, soy, nuts, and meat. D-serine acts as a co-agonist of NMDA receptors in the brain.",
        TYROSINE => "Conditionally essential — made from phenylalanine but may be needed from diet during stress. Direct precursor to thyroid hormones (T3, T4), dopamine, norepinephrine, adrenaline, and melanin. Found in cheese, soy, meat, fish, and eggs. May support cognitive performance under stress.",
        _ => "No description available.",
    }
}

// ---------------------------------------------------------------------------
// RDA / AI targets
// ---------------------------------------------------------------------------

/// Recommended Dietary Allowance (or Adequate Intake) and Tolerable Upper Intake Level.
#[derive(Debug, Clone, Copy)]
pub struct RdaTarget {
    /// RDA or AI value (the recommended daily amount).
    pub rda: Option<f64>,
    /// Tolerable Upper Intake Level. Exceeding this may pose health risks.
    pub ul: Option<f64>,
}

/// DRI life-stage groups the targets in [`get_rda`] vary by. The DRI
/// tables have more groups below 14; the app isn't built for children,
/// so younger ages use the 14-18 values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AgeBand {
    Teen,    // 14-18
    Young,   // 19-30
    Adult,   // 31-50
    Older,   // 51-70
    Elderly, // 71+
}

fn age_band(age: u32) -> AgeBand {
    match age {
        0..=18 => AgeBand::Teen,
        19..=30 => AgeBand::Young,
        31..=50 => AgeBand::Adult,
        51..=70 => AgeBand::Older,
        _ => AgeBand::Elderly,
    }
}

/// Returns the RDA/AI target for a nutrient, given biological sex and age.
///
/// `sex` should be `"male"` or `"female"` (case-insensitive). Values
/// follow the National Academies' Dietary Reference Intakes (the NIH
/// ODS fact sheets tabulate them), by life-stage group: 14-18, 19-30,
/// 31-50, 51-70 and 71+ (see [`AgeBand`]). Sodium and potassium use the
/// 2019 revision; the sodium "UL" is its chronic-disease risk
/// reduction intake.
pub fn get_rda(nutrient_id: i64, sex: &str, age: u32) -> Option<RdaTarget> {
    let male = sex.eq_ignore_ascii_case("male");
    let band = age_band(age);
    let teen = band == AgeBand::Teen;
    let over_50 = band >= AgeBand::Older;
    let over_70 = band == AgeBand::Elderly;
    // Male value, female value.
    let mf = |m: f64, f: f64| if male { m } else { f };
    let target = |rda: f64, ul: Option<f64>| Some(RdaTarget { rda: Some(rda), ul });

    match nutrient_id {
        WATER_METRIC_ID => target(DEFAULT_WATER_TARGET_ML, None),
        PROTEIN => target(if teen { mf(52.0, 46.0) } else { mf(56.0, 46.0) }, None),
        // FDA Daily Values. Other goals come from the profile.
        CARBOHYDRATE => target(275.0, None),
        TOTAL_FAT => target(78.0, None),
        // AHA: at most 1% of energy.
        TRANS_FAT => target(2.0, Some(2.0)),
        CHOLESTEROL => target(300.0, None),
        // WHO: at most 10% of energy.
        SUGAR => target(50.0, Some(50.0)),
        FIBER => target(
            match band {
                AgeBand::Teen => mf(38.0, 26.0),
                AgeBand::Young | AgeBand::Adult => mf(38.0, 25.0),
                AgeBand::Older | AgeBand::Elderly => mf(30.0, 21.0),
            },
            None,
        ),
        VITAMIN_A => target(mf(900.0, 700.0), None),
        RETINOL => Some(RdaTarget {
            rda: None,
            ul: Some(if teen { 2800.0 } else { 3000.0 }),
        }),
        VITAMIN_C => target(
            if teen { mf(75.0, 65.0) } else { mf(90.0, 75.0) },
            Some(if teen { 1800.0 } else { 2000.0 }),
        ),
        VITAMIN_D => target(if over_70 { 20.0 } else { 15.0 }, Some(100.0)),
        VITAMIN_E => target(15.0, Some(if teen { 800.0 } else { 1000.0 })),
        VITAMIN_K => target(if teen { 75.0 } else { mf(120.0, 90.0) }, None),
        THIAMIN => target(if teen { mf(1.2, 1.0) } else { mf(1.2, 1.1) }, None),
        RIBOFLAVIN => target(if teen { mf(1.3, 1.0) } else { mf(1.3, 1.1) }, None),
        NIACIN => target(mf(16.0, 14.0), Some(if teen { 30.0 } else { 35.0 })),
        PANTOTHENIC_ACID => target(5.0, None),
        VITAMIN_B6 => target(
            match band {
                AgeBand::Teen => mf(1.3, 1.2),
                AgeBand::Young | AgeBand::Adult => 1.3,
                AgeBand::Older | AgeBand::Elderly => mf(1.7, 1.5),
            },
            Some(if teen { 80.0 } else { 100.0 }),
        ),
        FOLATE => target(400.0, None),
        FOLIC_ACID => Some(RdaTarget {
            rda: None,
            ul: Some(if teen { 800.0 } else { 1000.0 }),
        }),
        VITAMIN_B12 => target(2.4, None),
        CALCIUM => target(
            if teen {
                1300.0
            } else if over_70 || (over_50 && !male) {
                1200.0
            } else {
                1000.0
            },
            Some(match band {
                AgeBand::Teen => 3000.0,
                AgeBand::Young | AgeBand::Adult => 2500.0,
                AgeBand::Older | AgeBand::Elderly => 2000.0,
            }),
        ),
        IRON => target(
            if teen {
                mf(11.0, 15.0)
            } else if male || over_50 {
                8.0
            } else {
                18.0
            },
            Some(45.0),
        ),
        MAGNESIUM => target(
            match band {
                AgeBand::Teen => mf(410.0, 360.0),
                AgeBand::Young => mf(400.0, 310.0),
                _ => mf(420.0, 320.0),
            },
            None,
        ),
        PHOSPHORUS => target(
            if teen { 1250.0 } else { 700.0 },
            Some(if over_70 { 3000.0 } else { 4000.0 }),
        ),
        POTASSIUM => target(
            if teen {
                mf(3000.0, 2300.0)
            } else {
                mf(3400.0, 2600.0)
            },
            None,
        ),
        SODIUM => target(1500.0, Some(2300.0)),
        ZINC => target(
            if teen { mf(11.0, 9.0) } else { mf(11.0, 8.0) },
            Some(if teen { 34.0 } else { 40.0 }),
        ),
        COPPER => target(
            if teen { 0.89 } else { 0.9 },
            Some(if teen { 8.0 } else { 10.0 }),
        ),
        MANGANESE => target(
            if teen { mf(2.2, 1.6) } else { mf(2.3, 1.8) },
            Some(if teen { 9.0 } else { 11.0 }),
        ),
        SELENIUM => target(55.0, Some(400.0)),
        IODINE => target(150.0, Some(if teen { 900.0 } else { 1100.0 })),
        // AI — no RDA established.
        BIOTIN => target(if teen { 25.0 } else { 30.0 }, None),
        ADDED_SUGARS => Some(RdaTarget {
            rda: None,
            // WHO: <10% of daily calories ≈ 50g on a 2,000-cal diet. Using
            // it as the UL so over-consumption shows as a warning.
            ul: Some(50.0),
        }),
        CHOLINE => target(
            if teen {
                mf(550.0, 400.0)
            } else {
                mf(550.0, 425.0)
            },
            Some(if teen { 3000.0 } else { 3500.0 }),
        ),
        // Linoleic acid AI.
        PUFA_18_2 => target(
            match band {
                AgeBand::Teen => mf(16.0, 11.0),
                AgeBand::Young | AgeBand::Adult => mf(17.0, 12.0),
                AgeBand::Older | AgeBand::Elderly => mf(14.0, 11.0),
            },
            None,
        ),
        // ALA AI.
        PUFA_18_3 => target(mf(1.6, 1.1), None),
        // Essential amino acids: DRI per kg for a 70 kg adult. Methionine
        // and phenylalanine take half of the value they share with cysteine
        // and tyrosine.
        HISTIDINE => target(0.98, None),
        ISOLEUCINE => target(1.33, None),
        LEUCINE => target(2.94, None),
        LYSINE => target(2.66, None),
        METHIONINE => target(0.67, None),
        PHENYLALANINE => target(1.16, None),
        THREONINE => target(1.4, None),
        TRYPTOPHAN => target(0.35, None),
        VALINE => target(1.68, None),
        // AI for water from food and drinks together.
        WATER => target(3700.0, None),
        // Dietary Guidelines: two standard drinks for men, one for women.
        ALCOHOL => Some(RdaTarget {
            rda: None,
            ul: Some(mf(28.0, 14.0)),
        }),
        // FDA.
        CAFFEINE => Some(RdaTarget {
            rda: None,
            ul: Some(400.0),
        }),
        _ => None,
    }
}

pub fn water_target_ml(db: &crate::db::Database) -> i32 {
    db.get_custom_target(WATER_METRIC_ID)
        .and_then(|(rda, _)| rda.map(|v| v as i32))
        .unwrap_or(DEFAULT_WATER_TARGET_ML.round() as i32)
}

/// Returns the effective RDA target for a nutrient, checking custom targets first.
pub fn get_effective_rda(
    db: &crate::db::Database,
    nutrient_id: i64,
    sex: &str,
    age: u32,
) -> Option<RdaTarget> {
    effective_rda_with(nutrient_id, sex, age, db.get_custom_target(nutrient_id))
}

/// Shared by single reads and the batched display of nutrient targets.
pub fn effective_rda_with(
    nutrient_id: i64,
    sex: &str,
    age: u32,
    custom: Option<(Option<f64>, Option<f64>)>,
) -> Option<RdaTarget> {
    target_for_day(nutrient_id, sex, age, None, custom)
}

/// Saturated fat uses the selected day's calorie budget, including activity.
/// A saved target and a saved upper limit replace their defaults independently.
pub fn target_for_day(
    nutrient_id: i64,
    sex: &str,
    age: u32,
    budget: Option<f64>,
    custom: Option<(Option<f64>, Option<f64>)>,
) -> Option<RdaTarget> {
    let default = if nutrient_id == SATURATED_FAT {
        budget.filter(|kcal| *kcal > 0.0).map(|kcal| {
            let grams = kcal * 0.10 / 9.0;
            RdaTarget {
                rda: Some(grams),
                ul: Some(grams),
            }
        })
    } else {
        get_rda(nutrient_id, sex, age)
    };
    if let Some((rda, ul)) = custom {
        if rda.is_some() || ul.is_some() {
            return Some(RdaTarget {
                rda: rda.or_else(|| default.and_then(|d| d.rda)),
                ul: ul.or_else(|| default.and_then(|d| d.ul)),
            });
        }
    }
    default
}

// ---------------------------------------------------------------------------
// BMR / TDEE calculations
// ---------------------------------------------------------------------------

/// Calculates Basal Metabolic Rate using the Mifflin-St Jeor equation.
///
/// - Male:   (10 * weight_kg) + (6.25 * height_cm) - (5 * age) + 5
/// - Female: (10 * weight_kg) + (6.25 * height_cm) - (5 * age) - 161
///
/// `sex` should be `"male"` or `"female"` (case-insensitive).
pub fn bmr_mifflin(sex: &str, weight_kg: f64, height_cm: f64, age: u32) -> f64 {
    let base = (10.0 * weight_kg) + (6.25 * height_cm) - (5.0 * age as f64);
    if sex.eq_ignore_ascii_case("male") {
        base + 5.0
    } else {
        base - 161.0
    }
}

/// Energy density of body fat — used to translate a weight-change goal
/// (kg/week) into a daily calorie deficit/surplus.
/// 1 kg of body fat ≈ 7 700 kcal (3 500 kcal/lb).
pub const KCAL_PER_KG_FAT: f64 = 7700.0;

/// Thermic Effect of Food coefficients (fraction of macro calories
/// spent on digestion / absorption / metabolism).
pub const TEF_PROTEIN: f64 = 0.25;
pub const TEF_CARBS: f64 = 0.08;
pub const TEF_FAT: f64 = 0.02;

/// Energy spent digesting/absorbing/metabolizing a meal containing the
/// given macronutrient grams. Each macro contributes its kcal value
/// (4/4/9) multiplied by its TEF coefficient.
pub fn tef_kcal(protein_g: f64, carbs_g: f64, fat_g: f64) -> f64 {
    let p = protein_g * 4.0 * TEF_PROTEIN;
    let c = carbs_g * 4.0 * TEF_CARBS;
    let f = fat_g * 9.0 * TEF_FAT;
    p + c + f
}

/// Body Mass Index (kg/m²).
pub fn bmi(weight_kg: f64, height_cm: f64) -> f64 {
    let h_m = height_cm / 100.0;
    weight_kg / (h_m * h_m)
}

/// WHO BMI category label for the given BMI value.
pub fn bmi_category(bmi: f64) -> &'static str {
    if bmi < 18.5 {
        "Underweight"
    } else if bmi < 25.0 {
        "Normal"
    } else if bmi < 30.0 {
        "Overweight"
    } else if bmi < 35.0 {
        "Obese I"
    } else if bmi < 40.0 {
        "Obese II"
    } else {
        "Obese III"
    }
}

/// Convert a signed weight-change goal (kg/week) into the corresponding
/// signed daily calorie delta. Negative kg/week (weight loss) → negative
/// kcal delta (deficit). Positive kg/week (gain) → positive kcal delta.
pub fn kcal_delta_per_day(kg_per_week: f64) -> f64 {
    kg_per_week * KCAL_PER_KG_FAT / 7.0
}

/// Compute the user's daily calorie budget from their profile and the
/// latest logged weight. Combines the base TDEE (custom calorie target
/// or preset multiplier × BMR), the global additional-activity delta,
/// the weight-goal deficit/surplus, and any per-day extra activities
/// (`extra_today_kcal` — sum of *included* activity log entries).
///
/// Automatic budgets need sex, age, height and a logged weight.
/// An explicit calorie target does not require any of those fields.
pub fn daily_calorie_budget(
    profile: &crate::db::UserProfile,
    latest_weight_kg: Option<f64>,
    extra_today_kcal: f64,
) -> Option<f64> {
    let is_custom = profile.activity_level.as_deref() == Some("custom");
    let extra = profile.additional_activity_kcal.unwrap_or(0.0);
    let base = if let Some(cal) = profile.calorie_target.filter(|_| is_custom) {
        f64::from(cal)
    } else {
        let bmr = bmr_mifflin(
            profile.sex.as_deref()?,
            latest_weight_kg?,
            profile.height_cm?,
            profile.age?,
        );
        if is_custom {
            bmr
        } else {
            tdee_for_profile(bmr, profile.activity_level.as_deref(), None)
        }
    };
    let kcal_delta = profile
        .weight_goal_kg_per_week
        .map(kcal_delta_per_day)
        .unwrap_or(0.0);
    Some(base + extra + kcal_delta + extra_today_kcal)
}

/// Protein, carbohydrate and fat goals in grams for the active calorie budget.
pub fn macro_grams(profile: &crate::db::UserProfile, budget: f64) -> [f64; 3] {
    [
        budget * f64::from(profile.protein_pct) / 400.0,
        budget * f64::from(profile.carbs_pct) / 400.0,
        budget * f64::from(profile.fat_pct) / 900.0,
    ]
}

/// Quick-select preset rates in lbs/week. 9 values at 0.5 lb/week
/// increments from -2 to +2.
pub const WEIGHT_GOAL_PRESETS_LBS: &[f64] =
    &[-2.00, -1.50, -1.00, -0.50, 0.00, 0.50, 1.00, 1.50, 2.00];

/// Quick-select preset rates in kg/week. 9 values at 0.25 kg/week
/// increments from -1 to +1.
pub const WEIGHT_GOAL_PRESETS_KG: &[f64] =
    &[-1.00, -0.75, -0.50, -0.25, 0.00, 0.25, 0.50, 0.75, 1.00];

/// Preset activity levels and their TDEE multipliers.
/// Tuple is `(key, label, description, multiplier)`.
pub const ACTIVITY_LEVELS: &[(&str, &str, &str, f64)] = &[
    ("sedentary", "Sedentary", "Little or no exercise", 1.2),
    (
        "light",
        "Lightly Active",
        "Light exercise 1-3 days/week",
        1.375,
    ),
    (
        "moderate",
        "Moderately Active",
        "Moderate exercise 3-5 days/week",
        1.55,
    ),
    (
        "active",
        "Very Active",
        "Hard exercise 6-7 days/week",
        1.725,
    ),
    (
        "very_active",
        "Extra Active",
        "Very hard exercise + physical job",
        1.9,
    ),
];

/// Returns the multiplier for a preset activity-level key, if known.
pub fn activity_multiplier(level: &str) -> Option<f64> {
    let key = level.to_ascii_lowercase();
    ACTIVITY_LEVELS
        .iter()
        .find(|(k, _, _, _)| *k == key)
        .map(|(_, _, _, m)| *m)
}

/// Returns the human-readable label for a preset activity-level key.
pub fn activity_label(level: &str) -> Option<&'static str> {
    let key = level.to_ascii_lowercase();
    ACTIVITY_LEVELS
        .iter()
        .find(|(k, _, _, _)| *k == key)
        .map(|(_, label, _, _)| *label)
}

/// Calculates Total Daily Energy Expenditure from BMR and an activity level.
///
/// Activity levels and their multipliers:
/// - `"sedentary"`:   1.2
/// - `"light"`:       1.375
/// - `"moderate"`:    1.55
/// - `"active"`:      1.725
/// - `"very_active"`: 1.9
///
/// Returns `None` if the activity level string is not recognised.
pub fn tdee(bmr: f64, activity_level: &str) -> Option<f64> {
    activity_multiplier(activity_level).map(|m| bmr * m)
}

/// Resolve a TDEE for a profile.
///
/// Base TDEE comes from the activity level:
/// - Preset levels → `bmr * preset_multiplier`
/// - `"custom"` → `bmr` (the user adds their own deltas)
/// - Unknown / `None` → fall back to `"moderate"`
///
/// `additional_activity_kcal` is then *added* to that base (it may be
/// negative for a less-active-than-usual day).
pub fn tdee_for_profile(
    bmr: f64,
    level: Option<&str>,
    additional_activity_kcal: Option<f64>,
) -> f64 {
    let level = level.unwrap_or("moderate");
    let base = if level.eq_ignore_ascii_case("custom") {
        bmr
    } else {
        tdee(bmr, level).unwrap_or(bmr * 1.55)
    };
    base + additional_activity_kcal.unwrap_or(0.0)
}

// ---------------------------------------------------------------------------
// Nutrient display groupings for UI
// ---------------------------------------------------------------------------

/// A (nutrient_id, display_name) pair used for ordered UI rendering.
pub type NutrientEntry = (i64, &'static str);

/// Macronutrient group — displayed first in the nutrition panel.
pub const MACRO_NUTRIENTS: &[NutrientEntry] = &[
    (ENERGY_KCAL, "Calories"),
    (PROTEIN, "Protein"),
    (TOTAL_FAT, "Total Fat"),
    (SATURATED_FAT, "Saturated Fat"),
    (MONOUNSATURATED_FAT, "Monounsaturated Fat"),
    (POLYUNSATURATED_FAT, "Polyunsaturated Fat"),
    (TRANS_FAT, "Trans Fat"),
    (CHOLESTEROL, "Cholesterol"),
    (CARBOHYDRATE, "Carbohydrate"),
    (FIBER, "Fiber"),
    (SUGAR, "Sugar"),
];

/// Vitamin group — displayed after macros.
pub const VITAMIN_NUTRIENTS: &[NutrientEntry] = &[
    (VITAMIN_A, "Vitamin A (RAE)"),
    (VITAMIN_C, "Vitamin C"),
    (VITAMIN_D, "Vitamin D"),
    (VITAMIN_E, "Vitamin E"),
    (VITAMIN_K, "Vitamin K"),
    (THIAMIN, "Thiamin (B1)"),
    (RIBOFLAVIN, "Riboflavin (B2)"),
    (NIACIN, "Niacin (B3)"),
    (PANTOTHENIC_ACID, "Pantothenic Acid (B5)"),
    (VITAMIN_B6, "Vitamin B6"),
    (BIOTIN, "Biotin (B7)"),
    (FOLATE, "Folate (DFE)"),
    (TOTAL_FOLATE, "Folate, total"),
    (FOLIC_ACID, "Folic acid"),
    (VITAMIN_B12, "Vitamin B12"),
];

/// Mineral group.
pub const MINERAL_NUTRIENTS: &[NutrientEntry] = &[
    (CALCIUM, "Calcium"),
    (IRON, "Iron"),
    (MAGNESIUM, "Magnesium"),
    (PHOSPHORUS, "Phosphorus"),
    (POTASSIUM, "Potassium"),
    (SODIUM, "Sodium"),
    (ZINC, "Zinc"),
    (COPPER, "Copper"),
    (MANGANESE, "Manganese"),
    (SELENIUM, "Selenium"),
    (IODINE, "Iodine"),
];

/// Fat breakdown — detailed fatty acid categories.
pub const FAT_BREAKDOWN: &[NutrientEntry] = &[
    (SATURATED_FAT, "Saturated"),
    (MONOUNSATURATED_FAT, "Monounsaturated"),
    (POLYUNSATURATED_FAT, "Polyunsaturated"),
    (TRANS_FAT, "Trans Fat"),
    (CHOLESTEROL, "Cholesterol"),
    (MUFA_18_1, "Oleic (18:1)"),
    (PUFA_18_2, "Linoleic (18:2, n-6)"),
    (PUFA_18_3, "Alpha-Linolenic (18:3)"),
    (EPA, "EPA (20:5, n-3)"),
    (DHA, "DHA (22:6, n-3)"),
];

/// Carb breakdown — sugars, fiber, starch.
pub const CARB_BREAKDOWN: &[NutrientEntry] = &[
    (FIBER, "Fiber (total)"),
    (FIBER_SOLUBLE, "Fiber (soluble)"),
    (FIBER_INSOLUBLE, "Fiber (insoluble)"),
    (SUGAR, "Sugars (total)"),
    (ADDED_SUGARS, "Added Sugars"),
    (SUCROSE, "Sucrose"),
    (GLUCOSE, "Glucose"),
    (FRUCTOSE, "Fructose"),
    (LACTOSE, "Lactose"),
    (STARCH, "Starch"),
];

/// Protein breakdown — essential amino acids.
pub const ESSENTIAL_AMINO_ACIDS: &[NutrientEntry] = &[
    (HISTIDINE, "Histidine"),
    (ISOLEUCINE, "Isoleucine"),
    (LEUCINE, "Leucine"),
    (LYSINE, "Lysine"),
    (METHIONINE, "Methionine"),
    (PHENYLALANINE, "Phenylalanine"),
    (THREONINE, "Threonine"),
    (TRYPTOPHAN, "Tryptophan"),
    (VALINE, "Valine"),
];

/// Non-essential amino acids.
pub const OTHER_AMINO_ACIDS: &[NutrientEntry] = &[
    (ALANINE, "Alanine"),
    (ARGININE, "Arginine"),
    (ASPARTIC_ACID, "Aspartic Acid"),
    (GLUTAMIC_ACID, "Glutamic Acid"),
    (GLYCINE, "Glycine"),
    (PROLINE, "Proline"),
    (SERINE, "Serine"),
    (TYROSINE, "Tyrosine"),
];

/// Additional vitamins and carotenoids.
pub const EXTRA_VITAMINS: &[NutrientEntry] = &[
    (CHOLINE, "Choline"),
    (RETINOL, "Retinol"),
    (BETA_CAROTENE, "Beta-Carotene"),
    (ALPHA_CAROTENE, "Alpha-Carotene"),
    (LYCOPENE, "Lycopene"),
    (LUTEIN_ZEAXANTHIN, "Lutein + Zeaxanthin"),
];

/// Other tracked compounds.
pub const OTHER_NUTRIENTS: &[NutrientEntry] = &[
    (WATER, "Water in food"),
    (ALCOHOL, "Alcohol"),
    (CAFFEINE, "Caffeine"),
    (THEOBROMINE, "Theobromine"),
];

/// A target without the long tail a calculated one has, like 10% of energy.
pub fn target_text(target: f64) -> String {
    let steps = if target < 1.0 { 1000.0 } else { 100.0 };
    ((target * steps).round() / steps).to_string()
}

pub fn format_grams(grams: f64) -> String {
    if !(grams > 0.0 && grams < 1.0) {
        return format!("{:.0}", grams);
    }
    // Two significant figures, without the trailing zeros.
    let decimals = (1 - grams.log10().floor() as i32).max(0) as usize;
    let shown = format!("{:.*}", decimals, grams);
    shown
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grams_are_whole_until_they_would_say_nothing() {
        assert_eq!(format_grams(450.0), "450");
        assert_eq!(format_grams(1.0), "1");
        assert_eq!(format_grams(1.4), "1");
        assert_eq!(format_grams(0.0), "0");
    }

    #[test]
    fn under_a_gram_keeps_the_fraction() {
        assert_eq!(format_grams(0.6), "0.6");
        assert_eq!(format_grams(0.1), "0.1");
        assert_eq!(format_grams(0.25), "0.25");
        assert_eq!(format_grams(0.126), "0.13");
        assert_eq!(format_grams(0.05), "0.05");
        assert_eq!(format_grams(0.004), "0.004");
        // Rounds up to a whole gram, and reads as one.
        assert_eq!(format_grams(0.999), "1");
    }

    #[test]
    fn test_nutrient_name_known() {
        assert_eq!(nutrient_name(ENERGY_KCAL), Some("Calories"));
        assert_eq!(nutrient_name(PROTEIN), Some("Protein"));
        assert_eq!(nutrient_name(SELENIUM), Some("Selenium"));
    }

    #[test]
    fn test_nutrient_name_unknown() {
        assert_eq!(nutrient_name(99999), None);
    }

    #[test]
    fn test_nutrient_unit() {
        assert_eq!(nutrient_unit(ENERGY_KCAL), "kcal");
        assert_eq!(nutrient_unit(PROTEIN), "g");
        assert_eq!(nutrient_unit(CALCIUM), "mg");
        assert_eq!(nutrient_unit(VITAMIN_A), "mcg");
    }

    #[test]
    fn test_nutrient_alias_canonical() {
        assert_eq!(nutrient_alias(ENERGY_KCAL), Some("calories"));
        assert_eq!(nutrient_alias(PROTEIN), Some("protein"));
        assert_eq!(nutrient_alias(TOTAL_FAT), Some("fat"));
        assert_eq!(nutrient_alias(CARBOHYDRATE), Some("carbs"));
        assert_eq!(nutrient_alias(SODIUM), Some("sodium"));
        // Unknown / unaliased nutrients return None so callers fall
        // back to the numeric id.
        assert_eq!(nutrient_alias(99999), None);
    }

    #[test]
    fn test_all_tracked_nutrients_resolve_in_every_table() {
        // Every entry in ALL_TRACKED_NUTRIENTS must have a name and a
        // unit (alias is optional). Catches drift where a new
        // nutrient gets added to the schema list but not to the
        // lookup tables.
        for &id in ALL_TRACKED_NUTRIENTS {
            assert!(
                nutrient_name(id).is_some(),
                "nutrient {} listed in ALL_TRACKED_NUTRIENTS but missing from nutrient_name",
                id
            );
            assert!(
                !nutrient_unit(id).is_empty(),
                "nutrient {} listed in ALL_TRACKED_NUTRIENTS but missing from nutrient_unit",
                id
            );
        }
    }

    #[test]
    fn test_iodine_biotin_added_sugars_are_wired_up() {
        // Each new nutrient must have a name, a unit, and a target visible
        // to the RDA lookup — otherwise it renders as blank in the UI.
        assert_eq!(nutrient_name(IODINE), Some("Iodine"));
        assert_eq!(nutrient_unit(IODINE), "mcg");
        let iodine = get_rda(IODINE, "male", 30).unwrap();
        assert_eq!(iodine.rda, Some(150.0));
        assert_eq!(iodine.ul, Some(1100.0));

        assert_eq!(nutrient_name(BIOTIN), Some("Biotin (B7)"));
        assert_eq!(nutrient_unit(BIOTIN), "mcg");
        let biotin = get_rda(BIOTIN, "female", 30).unwrap();
        assert_eq!(biotin.rda, Some(30.0));

        assert_eq!(nutrient_name(ADDED_SUGARS), Some("Added Sugars"));
        assert_eq!(nutrient_unit(ADDED_SUGARS), "g");
        let added = get_rda(ADDED_SUGARS, "male", 30).unwrap();
        assert_eq!(added.rda, None);
        assert_eq!(added.ul, Some(50.0));

        // Each new nutrient must appear in exactly one display group.
        assert!(VITAMIN_NUTRIENTS.iter().any(|(id, _)| *id == BIOTIN));
        assert!(MINERAL_NUTRIENTS.iter().any(|(id, _)| *id == IODINE));
        assert!(CARB_BREAKDOWN.iter().any(|(id, _)| *id == ADDED_SUGARS));
    }

    #[test]
    fn test_rda_male() {
        let rda = get_rda(PROTEIN, "male", 30).unwrap();
        assert_eq!(rda.rda, Some(56.0));
        assert_eq!(rda.ul, None);
    }

    #[test]
    fn test_rda_female() {
        let rda = get_rda(PROTEIN, "female", 30).unwrap();
        assert_eq!(rda.rda, Some(46.0));
    }

    #[test]
    fn test_rda_with_ul() {
        let rda = get_rda(CALCIUM, "male", 30).unwrap();
        assert_eq!(rda.rda, Some(1000.0));
        assert_eq!(rda.ul, Some(2500.0));
    }

    #[test]
    fn test_rda_sex_independent() {
        let m = get_rda(VITAMIN_D, "male", 30).unwrap();
        let f = get_rda(VITAMIN_D, "female", 30).unwrap();
        assert_eq!(m.rda, f.rda);
        assert_eq!(m.ul, f.ul);
    }

    #[test]
    fn test_rda_unknown_nutrient() {
        assert!(get_rda(ENERGY_KCAL, "male", 30).is_none());
        assert!(get_rda(99999, "male", 30).is_none());
    }

    // ── Age bands (DRI life-stage groups) ──

    fn rda_ul(id: i64, sex: &str, age: u32) -> (Option<f64>, Option<f64>) {
        let t = get_rda(id, sex, age).unwrap();
        (t.rda, t.ul)
    }

    #[test]
    fn test_rda_young_adult_19_30() {
        assert_eq!(rda_ul(MAGNESIUM, "male", 25), (Some(400.0), None));
        assert_eq!(rda_ul(MAGNESIUM, "female", 25), (Some(310.0), None));
        assert_eq!(rda_ul(IRON, "female", 25), (Some(18.0), Some(45.0)));
        assert_eq!(rda_ul(CALCIUM, "female", 25), (Some(1000.0), Some(2500.0)));
        assert_eq!(rda_ul(FIBER, "male", 25), (Some(38.0), None));
        assert_eq!(rda_ul(VITAMIN_B6, "male", 25), (Some(1.3), Some(100.0)));
        assert_eq!(rda_ul(VITAMIN_D, "female", 25), (Some(15.0), Some(100.0)));
    }

    #[test]
    fn test_rda_adult_31_50_magnesium_steps_up() {
        assert_eq!(rda_ul(MAGNESIUM, "male", 31), (Some(420.0), None));
        assert_eq!(rda_ul(MAGNESIUM, "female", 50), (Some(320.0), None));
        // Everything else matches the 19-30 group.
        assert_eq!(rda_ul(IRON, "female", 50), (Some(18.0), Some(45.0)));
        assert_eq!(rda_ul(CALCIUM, "female", 50), (Some(1000.0), Some(2500.0)));
    }

    #[test]
    fn test_rda_51_70() {
        // Iron drops to the male value after menopause.
        assert_eq!(rda_ul(IRON, "female", 51), (Some(8.0), Some(45.0)));
        assert_eq!(rda_ul(IRON, "male", 60), (Some(8.0), Some(45.0)));
        // Calcium rises for women at 51, for men only at 71; the UL
        // falls to 2,000 mg for both.
        assert_eq!(rda_ul(CALCIUM, "female", 60), (Some(1200.0), Some(2000.0)));
        assert_eq!(rda_ul(CALCIUM, "male", 60), (Some(1000.0), Some(2000.0)));
        assert_eq!(rda_ul(VITAMIN_B6, "male", 60), (Some(1.7), Some(100.0)));
        assert_eq!(rda_ul(VITAMIN_B6, "female", 60), (Some(1.5), Some(100.0)));
        assert_eq!(rda_ul(FIBER, "male", 60), (Some(30.0), None));
        assert_eq!(rda_ul(FIBER, "female", 60), (Some(21.0), None));
        assert_eq!(rda_ul(PUFA_18_2, "male", 60), (Some(14.0), None));
        assert_eq!(rda_ul(PUFA_18_2, "female", 60), (Some(11.0), None));
        assert_eq!(rda_ul(MAGNESIUM, "male", 60), (Some(420.0), None));
        assert_eq!(rda_ul(VITAMIN_D, "male", 70), (Some(15.0), Some(100.0)));
        assert_eq!(rda_ul(PHOSPHORUS, "male", 70), (Some(700.0), Some(4000.0)));
    }

    #[test]
    fn test_rda_71_plus() {
        assert_eq!(rda_ul(VITAMIN_D, "male", 71), (Some(20.0), Some(100.0)));
        assert_eq!(rda_ul(VITAMIN_D, "female", 85), (Some(20.0), Some(100.0)));
        assert_eq!(rda_ul(CALCIUM, "male", 75), (Some(1200.0), Some(2000.0)));
        assert_eq!(rda_ul(CALCIUM, "female", 75), (Some(1200.0), Some(2000.0)));
        assert_eq!(
            rda_ul(PHOSPHORUS, "female", 75),
            (Some(700.0), Some(3000.0))
        );
        assert_eq!(rda_ul(VITAMIN_B6, "female", 75), (Some(1.5), Some(100.0)));
        assert_eq!(rda_ul(IRON, "female", 75), (Some(8.0), Some(45.0)));
        assert_eq!(rda_ul(FIBER, "female", 75), (Some(21.0), None));
    }

    #[test]
    fn test_rda_14_18() {
        assert_eq!(rda_ul(CALCIUM, "male", 16), (Some(1300.0), Some(3000.0)));
        assert_eq!(
            rda_ul(PHOSPHORUS, "female", 16),
            (Some(1250.0), Some(4000.0))
        );
        assert_eq!(rda_ul(IRON, "female", 16), (Some(15.0), Some(45.0)));
        assert_eq!(rda_ul(IRON, "male", 18), (Some(11.0), Some(45.0)));
        assert_eq!(rda_ul(MAGNESIUM, "male", 18), (Some(410.0), None));
        assert_eq!(rda_ul(PROTEIN, "male", 16), (Some(52.0), None));
        assert_eq!(rda_ul(ZINC, "female", 16), (Some(9.0), Some(34.0)));
        assert_eq!(rda_ul(VITAMIN_C, "female", 16), (Some(65.0), Some(1800.0)));
        // No DRI groups below 14 here: younger ages use these values.
        assert_eq!(get_rda(CALCIUM, "male", 12).unwrap().rda, Some(1300.0));
    }

    #[test]
    fn targets_and_limits_use_the_reported_form() {
        assert_eq!(rda_ul(1190, "female", 32), (Some(400.0), None));
        assert!(get_rda(1177, "female", 32).is_none());
        assert_eq!(rda_ul(1186, "male", 25), (None, Some(1000.0)));
        assert_eq!(rda_ul(1186, "male", 16), (None, Some(800.0)));
        assert_eq!(rda_ul(1106, "male", 25), (Some(900.0), None));
        assert_eq!(rda_ul(1105, "male", 25), (None, Some(3000.0)));
        assert_eq!(rda_ul(1105, "female", 14), (None, Some(2800.0)));
        assert!(get_rda(BETA_CAROTENE, "male", 25).is_none());
    }

    #[test]
    fn test_rda_age_independent_nutrients_match_across_adult_bands() {
        for id in [
            PROTEIN,
            VITAMIN_A,
            VITAMIN_C,
            FOLATE,
            VITAMIN_B12,
            ZINC,
            SELENIUM,
            CHOLINE,
        ] {
            for sex in ["male", "female"] {
                let young = rda_ul(id, sex, 25);
                for age in [40, 60, 80] {
                    assert_eq!(rda_ul(id, sex, age), young, "nutrient {id} {sex} age {age}");
                }
            }
        }
    }

    #[test]
    fn test_bmr_male() {
        // 80 kg, 180 cm, 30 years, male
        // (10*80) + (6.25*180) - (5*30) + 5 = 800 + 1125 - 150 + 5 = 1780
        let bmr = bmr_mifflin("male", 80.0, 180.0, 30);
        assert!((bmr - 1780.0).abs() < 0.01);
    }

    #[test]
    fn test_bmr_female() {
        // 60 kg, 165 cm, 25 years, female
        // (10*60) + (6.25*165) - (5*25) - 161 = 600 + 1031.25 - 125 - 161 = 1345.25
        let bmr = bmr_mifflin("female", 60.0, 165.0, 25);
        assert!((bmr - 1345.25).abs() < 0.01);
    }

    #[test]
    fn test_tdee_levels() {
        let bmr = 1800.0;
        assert!((tdee(bmr, "sedentary").unwrap() - 2160.0).abs() < 0.01);
        assert!((tdee(bmr, "light").unwrap() - 2475.0).abs() < 0.01);
        assert!((tdee(bmr, "moderate").unwrap() - 2790.0).abs() < 0.01);
        assert!((tdee(bmr, "active").unwrap() - 3105.0).abs() < 0.01);
        assert!((tdee(bmr, "very_active").unwrap() - 3420.0).abs() < 0.01);
    }

    #[test]
    fn test_tdee_invalid_level() {
        assert!(tdee(1800.0, "couch_potato").is_none());
    }

    #[test]
    fn test_activity_multiplier_lookup() {
        assert_eq!(activity_multiplier("sedentary"), Some(1.2));
        assert_eq!(activity_multiplier("MODERATE"), Some(1.55));
        assert_eq!(activity_multiplier("custom"), None);
        assert_eq!(activity_multiplier("bogus"), None);
    }

    #[test]
    fn test_activity_label_lookup() {
        assert_eq!(activity_label("sedentary"), Some("Sedentary"));
        assert_eq!(activity_label("very_active"), Some("Extra Active"));
        assert_eq!(activity_label("custom"), None);
    }

    #[test]
    fn test_tdee_for_profile_preset() {
        let bmr = 1800.0;
        assert!((tdee_for_profile(bmr, Some("sedentary"), None) - 2160.0).abs() < 0.01);
        // Additional-activity stacks on top of preset multipliers
        assert!((tdee_for_profile(bmr, Some("active"), Some(500.0)) - 3605.0).abs() < 0.01);
        // Negative deltas pull TDEE below the preset baseline
        assert!((tdee_for_profile(bmr, Some("moderate"), Some(-200.0)) - 2590.0).abs() < 0.01);
    }

    #[test]
    fn test_tdee_for_profile_custom_with_additional() {
        let bmr = 1800.0;
        // Custom: BMR + extra exercise calories
        assert!((tdee_for_profile(bmr, Some("custom"), Some(500.0)) - 2300.0).abs() < 0.01);
    }

    #[test]
    fn test_tdee_for_profile_custom_no_additional() {
        let bmr = 1800.0;
        // Custom with nothing extra → just BMR
        assert!((tdee_for_profile(bmr, Some("custom"), None) - 1800.0).abs() < 0.01);
    }

    #[test]
    fn test_daily_calorie_budget_combines_all_components() {
        use crate::db::UserProfile;
        let profile = UserProfile {
            sex: Some("male".to_string()),
            age: Some(30),
            height_cm: Some(180.0),
            activity_level: Some("moderate".to_string()),
            additional_activity_kcal: Some(200.0),
            weight_goal_kg_per_week: Some(-0.5), // ~−550 kcal/day
            ..Default::default()
        };

        // BMR(male, 80kg, 180cm, 30) = 1780; TDEE moderate = 1780*1.55 ≈ 2759
        // + extra 200 − deficit ~550 ≈ 2409
        let budget = daily_calorie_budget(&profile, Some(80.0), 0.0).unwrap();
        assert!((budget - 2409.0).abs() < 5.0);

        // Day-specific extra activities stack on top
        let budget_with_extra = daily_calorie_budget(&profile, Some(80.0), 300.0).unwrap();
        assert!((budget_with_extra - (budget + 300.0)).abs() < 0.1);
    }

    #[test]
    fn test_daily_calorie_budget_returns_none_without_data() {
        use crate::db::UserProfile;
        let profile = UserProfile::default();
        assert!(daily_calorie_budget(&profile, None, 0.0).is_none());
        assert!(daily_calorie_budget(&profile, Some(80.0), 0.0).is_none()); // missing sex etc.
    }

    #[test]
    fn test_bmi_calculation() {
        // 80 kg / (1.80 m)² = 24.69
        let v = bmi(80.0, 180.0);
        assert!((v - 24.69).abs() < 0.01);
    }

    #[test]
    fn test_bmi_categories() {
        assert_eq!(bmi_category(17.0), "Underweight");
        assert_eq!(bmi_category(22.0), "Normal");
        assert_eq!(bmi_category(27.0), "Overweight");
        assert_eq!(bmi_category(32.0), "Obese I");
        assert_eq!(bmi_category(37.0), "Obese II");
        assert_eq!(bmi_category(42.0), "Obese III");
        // Boundary checks (the lower bound is "Normal")
        assert_eq!(bmi_category(18.5), "Normal");
        assert_eq!(bmi_category(25.0), "Overweight");
    }

    #[test]
    fn test_tef_kcal_macro_breakdown() {
        // 100g protein × 4 kcal × 0.25 = 100
        // 100g carbs × 4 kcal × 0.08 = 32
        // 50g fat × 9 kcal × 0.02 = 9
        // Total = 141
        let v = tef_kcal(100.0, 100.0, 50.0);
        assert!((v - 141.0).abs() < 0.01);
    }

    #[test]
    fn test_tef_kcal_zero_for_empty_day() {
        assert_eq!(tef_kcal(0.0, 0.0, 0.0), 0.0);
    }

    #[test]
    fn test_tef_kcal_protein_dominates() {
        // 200g of pure protein should produce ~200 kcal of TEF
        let v = tef_kcal(200.0, 0.0, 0.0);
        assert!((v - 200.0).abs() < 0.01);
    }

    #[test]
    fn test_kcal_delta_per_day_loss_and_gain() {
        // 0.5 kg/week loss → ~550 kcal/day deficit
        assert!((kcal_delta_per_day(-0.5) + 550.0).abs() < 1.0);
        // 1 kg/week loss → ~1100 kcal/day deficit
        assert!((kcal_delta_per_day(-1.0) + 1100.0).abs() < 1.0);
        // 0.25 kg/week gain → ~275 kcal/day surplus
        assert!((kcal_delta_per_day(0.25) - 275.0).abs() < 1.0);
        // 0 kg/week → 0
        assert_eq!(kcal_delta_per_day(0.0), 0.0);
    }

    #[test]
    fn test_tdee_for_profile_default() {
        let bmr = 1800.0;
        // No level set → moderate (1.55)
        assert!((tdee_for_profile(bmr, None, None) - 2790.0).abs() < 0.01);
        // Unknown preset → moderate fallback
        assert!((tdee_for_profile(bmr, Some("nonsense"), None) - 2790.0).abs() < 0.01);
    }

    #[test]
    fn test_key_macros() {
        assert_eq!(KEY_MACROS, [ENERGY_KCAL, PROTEIN, TOTAL_FAT, CARBOHYDRATE]);
    }

    #[test]
    fn test_display_groups_non_empty() {
        assert!(!MACRO_NUTRIENTS.is_empty());
        assert!(!VITAMIN_NUTRIENTS.is_empty());
        assert!(!MINERAL_NUTRIENTS.is_empty());
    }

    // ── get_effective_rda with custom overrides ──

    #[test]
    fn test_effective_rda_no_custom_returns_default() {
        let db = crate::db::Database::open_in_memory().unwrap();
        let result = get_effective_rda(&db, PROTEIN, "male", 30);
        assert!(result.is_some());
        assert_eq!(result.unwrap().rda, Some(56.0));
    }

    #[test]
    fn test_effective_rda_custom_overrides_both() {
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_custom_target(PROTEIN, Some(100.0), Some(200.0));

        let result = get_effective_rda(&db, PROTEIN, "male", 30).unwrap();
        assert_eq!(result.rda, Some(100.0));
        assert_eq!(result.ul, Some(200.0));
    }

    #[test]
    fn test_effective_rda_custom_rda_only_keeps_default_ul() {
        let db = crate::db::Database::open_in_memory().unwrap();
        // Calcium has default UL of 2500
        db.set_custom_target(CALCIUM, Some(1500.0), None);

        let result = get_effective_rda(&db, CALCIUM, "male", 30).unwrap();
        assert_eq!(result.rda, Some(1500.0));
        assert_eq!(result.ul, Some(2500.0)); // default UL preserved
    }

    #[test]
    fn test_effective_rda_custom_ul_only_keeps_default_rda() {
        let db = crate::db::Database::open_in_memory().unwrap();
        // Calcium has default RDA of 1000
        db.set_custom_target(CALCIUM, None, Some(3000.0));

        let result = get_effective_rda(&db, CALCIUM, "male", 30).unwrap();
        assert_eq!(result.rda, Some(1000.0)); // default RDA preserved
        assert_eq!(result.ul, Some(3000.0));
    }

    #[test]
    fn test_effective_rda_unknown_nutrient_no_custom() {
        let db = crate::db::Database::open_in_memory().unwrap();
        // Energy (1008) has no RDA in get_rda
        let result = get_effective_rda(&db, ENERGY_KCAL, "male", 30);
        assert!(result.is_none());
    }

    #[test]
    fn test_effective_rda_unknown_nutrient_with_custom() {
        let db = crate::db::Database::open_in_memory().unwrap();
        // Energy has no default RDA, but we can set a custom one
        db.set_custom_target(ENERGY_KCAL, Some(2000.0), Some(3500.0));

        let result = get_effective_rda(&db, ENERGY_KCAL, "male", 30).unwrap();
        assert_eq!(result.rda, Some(2000.0));
        assert_eq!(result.ul, Some(3500.0));
    }

    #[test]
    fn test_effective_rda_custom_both_none_returns_default() {
        let db = crate::db::Database::open_in_memory().unwrap();
        // Set custom with both None — should fall through to default
        db.set_custom_target(PROTEIN, None, None);

        let result = get_effective_rda(&db, PROTEIN, "male", 30);
        // get_custom_target returns Some((None, None)), but the function
        // checks if rda.is_some() || ul.is_some() — both false, so returns default
        assert!(result.is_some());
        assert_eq!(result.unwrap().rda, Some(56.0));
    }

    // ── Nutrient Description ──

    #[test]
    fn test_nutrient_description_exists_for_key_nutrients() {
        assert!(!nutrient_description(PROTEIN).is_empty());
        assert!(!nutrient_description(VITAMIN_C).is_empty());
        assert!(!nutrient_description(CALCIUM).is_empty());
    }

    #[test]
    fn test_nutrient_description_unknown_has_fallback() {
        assert_eq!(nutrient_description(99999), "No description available.");
    }

    // ── Nutrient Groups ──

    #[test]
    fn test_fat_breakdown_non_empty() {
        assert!(!FAT_BREAKDOWN.is_empty());
    }

    #[test]
    fn test_carb_breakdown_non_empty() {
        assert!(!CARB_BREAKDOWN.is_empty());
    }

    #[test]
    fn test_essential_amino_acids_non_empty() {
        assert!(!ESSENTIAL_AMINO_ACIDS.is_empty());
    }

    #[test]
    fn test_other_amino_acids_non_empty() {
        assert!(!OTHER_AMINO_ACIDS.is_empty());
    }

    #[test]
    fn test_extra_vitamins_non_empty() {
        assert!(!EXTRA_VITAMINS.is_empty());
    }

    #[test]
    fn test_other_nutrients_non_empty() {
        assert!(!OTHER_NUTRIENTS.is_empty());
    }

    // ── Water Target ──

    #[test]
    fn test_water_default_rda_returns_target() {
        let rda = get_rda(WATER_METRIC_ID, "male", 30);
        assert!(rda.is_some());
        let t = rda.unwrap();
        assert_eq!(t.rda, Some(DEFAULT_WATER_TARGET_ML));
        assert_eq!(t.ul, None);
    }

    #[test]
    fn test_water_target_ml_uses_default() {
        let db = crate::db::Database::open_in_memory().unwrap();
        let target = water_target_ml(&db);
        assert_eq!(target, DEFAULT_WATER_TARGET_ML as i32);
    }

    #[test]
    fn test_water_target_ml_uses_custom_when_set() {
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_setting("water_target_ml", "3500").unwrap();
        let target = water_target_ml(&db);
        assert_eq!(target, 3500);
    }

    #[test]
    fn test_water_target_ml_falls_back_to_default_on_garbage_setting() {
        let db = crate::db::Database::open_in_memory().unwrap();
        assert!(db.set_setting("water_target_ml", "not-a-number").is_err());
        // Older clients could persist invalid text. Verify the read fallback
        // independently of the current writer's validation.
        db.conn()
            .execute(
                "INSERT INTO app_settings(key, value) VALUES ('water_target_ml', 'not-a-number')",
                [],
            )
            .unwrap();
        let target = water_target_ml(&db);
        assert_eq!(target, DEFAULT_WATER_TARGET_ML as i32);
    }

    #[test]
    fn test_water_effective_rda_prefers_custom_over_default() {
        // The generic editor and water display use the same setting.
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_custom_target(WATER_METRIC_ID, Some(4000.0), None);
        let eff = get_effective_rda(&db, WATER_METRIC_ID, "female", 25).unwrap();
        assert_eq!(eff.rda, Some(4000.0));
    }

    struct ParityFixture {
        name: &'static str,
        sex: &'static str,
        age: u32,
        height_cm: f64,
        weight_kg: f64,
        activity: &'static str,
        calorie_target: Option<i32>,
        protein_pct: i32,
        carbs_pct: i32,
        fat_pct: i32,
        weight_goal_kg_per_week: f64,
        additional_activity_kcal: f64,
        expected_bmr: f64,
        expected_budget: f64,
        expected_kcal_delta: f64,
        expected_protein_g: i32,
        expected_carbs_g: i32,
        expected_fat_g: i32,
    }

    fn parity_fixtures() -> Vec<ParityFixture> {
        vec![
            ParityFixture {
                name: "male sedentary maintenance",
                sex: "male",
                age: 30,
                height_cm: 180.0,
                weight_kg: 80.0,
                activity: "sedentary",
                calorie_target: None,
                protein_pct: 30,
                carbs_pct: 40,
                fat_pct: 30,
                weight_goal_kg_per_week: 0.0,
                additional_activity_kcal: 0.0,
                expected_bmr: 1780.0,
                expected_budget: 2136.0,
                expected_kcal_delta: 0.0,
                expected_protein_g: 160,
                expected_carbs_g: 214,
                expected_fat_g: 71,
            },
            ParityFixture {
                name: "female moderate −0.5 kg/wk",
                sex: "female",
                age: 28,
                height_cm: 165.0,
                weight_kg: 65.0,
                activity: "moderate",
                calorie_target: None,
                protein_pct: 25,
                carbs_pct: 50,
                fat_pct: 25,
                weight_goal_kg_per_week: -0.5,
                additional_activity_kcal: 0.0,
                expected_bmr: 1380.25,
                expected_budget: 1589.3875,
                expected_kcal_delta: -550.0,
                expected_protein_g: 99,
                expected_carbs_g: 199,
                expected_fat_g: 44,
            },
            ParityFixture {
                name: "male custom override 2500",
                sex: "male",
                age: 40,
                height_cm: 175.0,
                weight_kg: 90.0,
                activity: "custom",
                calorie_target: Some(2500),
                protein_pct: 35,
                carbs_pct: 40,
                fat_pct: 25,
                weight_goal_kg_per_week: 0.0,
                additional_activity_kcal: 0.0,
                expected_bmr: 1798.75,
                expected_budget: 2500.0,
                expected_kcal_delta: 0.0,
                expected_protein_g: 219,
                expected_carbs_g: 250,
                expected_fat_g: 69,
            },
            ParityFixture {
                name: "female very_active +0.25 kg/wk",
                sex: "female",
                age: 35,
                height_cm: 170.0,
                weight_kg: 70.0,
                activity: "very_active",
                calorie_target: None,
                protein_pct: 30,
                carbs_pct: 45,
                fat_pct: 25,
                weight_goal_kg_per_week: 0.25,
                additional_activity_kcal: 0.0,
                expected_bmr: 1426.5,
                expected_budget: 2985.35,
                expected_kcal_delta: 275.0,
                expected_protein_g: 224,
                expected_carbs_g: 336,
                expected_fat_g: 83,
            },
            ParityFixture {
                name: "male light +300 extra kcal",
                sex: "male",
                age: 25,
                height_cm: 178.0,
                weight_kg: 72.0,
                activity: "light",
                calorie_target: None,
                protein_pct: 30,
                carbs_pct: 45,
                fat_pct: 25,
                weight_goal_kg_per_week: 0.0,
                additional_activity_kcal: 300.0,
                expected_bmr: 1712.5,
                expected_budget: 2654.6875,
                expected_kcal_delta: 0.0,
                expected_protein_g: 199,
                expected_carbs_g: 299,
                expected_fat_g: 74,
            },
        ]
    }

    fn fixture_to_profile(f: &ParityFixture) -> crate::db::UserProfile {
        crate::db::UserProfile {
            age: Some(f.age),
            sex: Some(f.sex.to_string()),
            height_cm: Some(f.height_cm),
            weight_kg: Some(f.weight_kg),
            activity_level: Some(f.activity.to_string()),
            calorie_target: f.calorie_target,
            protein_pct: f.protein_pct,
            carbs_pct: f.carbs_pct,
            fat_pct: f.fat_pct,
            nutrition_mode: "macros".to_string(),
            additional_activity_kcal: Some(f.additional_activity_kcal),
            weight_goal_kg_per_week: Some(f.weight_goal_kg_per_week),
            tef_enabled: false,
        }
    }

    // 0.01 kcal tolerance — tighter than any user-visible rounding,
    // loose enough to absorb f64 last-bit drift across stacks. A
    // failure at this epsilon means the math really has diverged.
    const PARITY_EPSILON: f64 = 0.01;

    fn assert_close(name: &str, what: &str, expected: f64, actual: f64) {
        let delta = (expected - actual).abs();
        assert!(
            delta < PARITY_EPSILON,
            "[{}] {}: expected {}, got {} (delta={})",
            name,
            what,
            expected,
            actual,
            delta,
        );
    }

    #[test]
    fn parity_snapshot_bmr() {
        for f in parity_fixtures() {
            let actual = bmr_mifflin(f.sex, f.weight_kg, f.height_cm, f.age);
            assert_close(f.name, "bmr", f.expected_bmr, actual);
        }
    }

    #[test]
    fn parity_snapshot_kcal_delta() {
        for f in parity_fixtures() {
            let actual = kcal_delta_per_day(f.weight_goal_kg_per_week);
            assert_close(f.name, "kcal_delta", f.expected_kcal_delta, actual);
        }
    }

    #[test]
    fn parity_snapshot_daily_calorie_budget() {
        for f in parity_fixtures() {
            let profile = fixture_to_profile(&f);
            let actual = daily_calorie_budget(&profile, Some(f.weight_kg), 0.0)
                .expect("budget must resolve when all profile fields are set");
            assert_close(f.name, "budget", f.expected_budget, actual);
        }
    }

    #[test]
    fn parity_snapshot_macro_grams() {
        // The TUI computes macro grams inline rather than via a
        // helper (see `src/ui/profile.rs`). Mirror the exact formula
        // here so the snapshot covers the same code path that ships
        // to users.
        for f in parity_fixtures() {
            let budget = f.expected_budget;
            let protein = (budget * (f.protein_pct as f64) / 100.0 / 4.0).round() as i32;
            let carbs = (budget * (f.carbs_pct as f64) / 100.0 / 4.0).round() as i32;
            let fat = (budget * (f.fat_pct as f64) / 100.0 / 9.0).round() as i32;
            assert_eq!(f.expected_protein_g, protein, "[{}] protein_g", f.name,);
            assert_eq!(f.expected_carbs_g, carbs, "[{}] carbs_g", f.name,);
            assert_eq!(f.expected_fat_g, fat, "[{}] fat_g", f.name,);
        }
    }
}
