/**
 * Educational nutrient descriptions — ported verbatim from the Rust
 * TUI's `nutrition.rs::nutrient_description`. Keep in sync when the
 * TUI copy changes so both apps tell the same story on hover.
 *
 * Keyed by the USDA nutrient ID as string (same shape as NID).
 */

import { NID } from "./nutrients";

const DESCRIPTIONS: Record<string, string> = {
  [NID.ENERGY]:
    "Total energy from food. Your body uses calories for all functions — breathing, movement, digestion, and brain activity. Basal metabolic rate (BMR) accounts for 60-75% of daily expenditure. Excess calories are stored as fat; a deficit of ~3,500 kcal roughly equals one pound of body weight change.",
  [NID.PROTEIN]:
    "Builds and repairs muscle, skin, enzymes, and hormones. Made of amino acids, 9 of which are essential from diet. Aim for 0.8g/kg body weight minimum, or 1.2-2.0g/kg if active or building muscle. Higher protein intake also increases satiety, helping with appetite control.",
  [NID.FAT]:
    "Concentrated energy source at 9 cal/g (vs 4 for carbs/protein). Needed for hormone production, cell membranes, and absorption of fat-soluble vitamins A, D, E, and K. Aim for 20-35% of total calories. Prioritize unsaturated fats from fish, nuts, avocado, and olive oil.",
  [NID.CARBS]:
    "Your body's preferred energy source at 4 cal/g. Broken down into glucose to fuel muscles, brain, and organs. The brain alone uses ~120g/day. Choose complex carbs (whole grains, legumes, vegetables) over refined for sustained energy and better blood sugar control.",
  [NID.FIBER]:
    "Indigestible plant matter that feeds beneficial gut bacteria, slows digestion, and helps regulate blood sugar and cholesterol. Most adults need 25-38g/day but average only ~15g. Soluble fiber (oats, beans) lowers cholesterol; insoluble fiber (whole grains, vegetables) promotes regularity.",
  [NID.SUGAR]:
    "Simple carbohydrates that digest quickly. Naturally present in fruit (fructose) and dairy (lactose), or added during processing. The WHO recommends limiting added sugars to <10% of calories (~50g on a 2,000 cal diet). Check labels — added sugars hide in sauces, breads, and drinks.",
  [NID.ADDED_SUGARS]:
    "Sugars and syrups added during processing or preparation — not those naturally present in fruit or milk. Drive most of the overconsumption problem: soft drinks, candy, baked goods, and sauces. FDA Daily Value is 50g on a 2,000 cal diet; Dietary Guidelines recommend <10% of calories from added sugar.",
  [NID.SATURATED_FAT]:
    "Solid at room temperature. Found in meat, dairy, butter, and coconut oil. The AHA recommends <10% of calories from saturated fat. High intake is linked to elevated LDL cholesterol and cardiovascular risk, though the relationship is more nuanced than once believed.",
  [NID.MONOUNSATURATED_FAT]:
    "Heart-healthy fat found in olive oil, avocados, nuts, and seeds. A cornerstone of the Mediterranean diet. May help reduce LDL cholesterol while maintaining HDL. Replacing saturated fat with monounsaturated fat is associated with lower cardiovascular risk.",
  [NID.POLYUNSATURATED_FAT]:
    "Essential fats your body can't synthesize. Includes omega-3 (anti-inflammatory, brain health) and omega-6 (cell structure, immune function). Found in fatty fish, flaxseed, walnuts, and vegetable oils. Modern diets often have too much omega-6 relative to omega-3.",
  [NID.TRANS_FAT]:
    "Artificially created by hydrogenating vegetable oils. Raises LDL ('bad') cholesterol and lowers HDL ('good') cholesterol — the worst combination for heart health. Banned in many countries. Check labels for 'partially hydrogenated oils.' Best avoided entirely.",
  [NID.CHOLESTEROL]:
    "Waxy substance used to build cell membranes, hormones, and bile acids. Your liver produces ~1,000mg/day. Dietary cholesterol (eggs, shellfish) has less impact on blood levels than once thought. Saturated and trans fats have a stronger effect on blood cholesterol.",
  [NID.VITAMIN_A]:
    "Essential for vision (especially night vision), immune function, and skin health. Found as retinol in animal foods (liver, dairy) and as beta-carotene in plants (carrots, sweet potatoes). Deficiency causes night blindness. Excess from supplements can be toxic — food sources are safe.",
  [NID.VITAMIN_C]:
    "Powerful antioxidant that supports immune function, collagen synthesis, and iron absorption. Found in citrus, peppers, strawberries, and broccoli. Deficiency causes scurvy (rare today). Needs increase with smoking, stress, and illness. Water-soluble — excess is excreted, not stored.",
  [NID.VITAMIN_D]:
    "The sunshine vitamin. Critical for calcium absorption, bone mineralization, immune function, and mood regulation. Your skin makes it from UVB sunlight, but deficiency is very common, especially in northern latitudes. Few foods contain it naturally — fatty fish, egg yolks, and fortified foods are best sources.",
  [NID.VITAMIN_E]:
    "Fat-soluble antioxidant that protects cell membranes from oxidative damage. Important for immune function and skin health. Found in nuts (especially almonds), sunflower seeds, vegetable oils, and spinach. Deficiency is rare but can cause nerve damage. Best absorbed with dietary fat.",
  [NID.VITAMIN_K]:
    "Essential for blood clotting and bone metabolism. K1 (phylloquinone) from leafy greens like kale and spinach; K2 (menaquinone) from fermented foods, cheese, and gut bacteria. Deficiency causes impaired clotting. People on blood thinners should maintain consistent intake.",
  [NID.VITAMIN_B1]:
    "Vitamin B1. Converts carbohydrates to energy and supports nerve function. Found in whole grains, pork, legumes, and fortified cereals. Deficiency causes beriberi (nerve/heart damage) and is common in heavy alcohol use. Needs increase with high carbohydrate intake.",
  [NID.VITAMIN_B2]:
    "Vitamin B2. Key player in energy metabolism — helps convert food to ATP. Supports cell growth, skin health, and vision. Found in dairy, eggs, lean meats, and leafy greens. Deficiency causes cracked lips, sore throat, and light sensitivity. Destroyed by UV light.",
  [NID.VITAMIN_B3]:
    "Vitamin B3. Supports energy metabolism, DNA repair, and skin health. Found in meat, fish, poultry, and fortified grains. The body can also make it from tryptophan. Severe deficiency causes pellagra (dermatitis, diarrhea, dementia). High-dose supplements can cause flushing.",
  [NID.VITAMIN_B5]:
    "Vitamin B5. Component of coenzyme A, which is crucial for fatty acid synthesis and energy metabolism. Found in virtually all foods — the name means 'from everywhere' in Greek. Deficiency is extremely rare. Richest sources include liver, sunflower seeds, and avocado.",
  [NID.VITAMIN_B6]:
    "Supports over 100 enzyme reactions, primarily in protein metabolism. Important for brain development, immune function, and hemoglobin production. Found in poultry, fish, potatoes, and bananas. Needs increase with higher protein intake. Excess from supplements can cause nerve damage.",
  [NID.FOLATE]:
    "Vitamin B9. The intake target uses dietary folate equivalents (DFE), which account for differences in absorption. See Folic acid for the upper limit.",
  [NID.TOTAL_FOLATE]:
    "The total folate reported on the food record, before any adjustment to dietary folate equivalents (DFE).",
  [NID.FOLIC_ACID]:
    "Folic acid is used in fortified foods and supplements. Naturally occurring food folate does not count toward this upper limit. Other supplemental forms may be missing from this total.",
  [NID.VITAMIN_B12]:
    "Needed for nerve function, red blood cell formation, and DNA synthesis. Found only in animal products (meat, fish, dairy, eggs) and fortified foods. Deficiency causes megaloblastic anemia and nerve damage. Common in vegans and older adults with reduced absorption.",
  [NID.BIOTIN]:
    "Vitamin B7. Cofactor for carboxylase enzymes involved in fatty acid, glucose, and amino acid metabolism. Widely found in food — eggs, nuts, seeds, salmon, sweet potato. Deficiency is rare in well-fed adults; can occur with prolonged raw-egg-white consumption (avidin binds biotin).",
  [NID.CALCIUM]:
    "Most abundant mineral in the body — 99% is in bones and teeth. Also enables muscle contraction, nerve signaling, and blood clotting. Adults need 1,000-1,200mg/day. Dairy is the richest source; also found in fortified plant milks, tofu, and leafy greens. Vitamin D is required for absorption.",
  [NID.IRON]:
    "Carries oxygen in blood via hemoglobin and in muscles via myoglobin. Heme iron (meat, fish) absorbs 2-3x better than non-heme iron (plants, fortified foods). Vitamin C enhances absorption. Deficiency is the most common nutritional deficiency worldwide, causing anemia and fatigue.",
  [NID.MAGNESIUM]:
    "Involved in 300+ enzyme reactions including energy production, muscle/nerve function, blood sugar control, and bone health. Found in nuts, seeds, leafy greens, and whole grains. Many adults are mildly deficient. Symptoms include cramps, fatigue, and poor sleep.",
  [NID.PHOSPHORUS]:
    "Works with calcium for bone and teeth strength — 85% is stored there. Also key in energy production (ATP), DNA/RNA structure, and acid-base balance. Found in dairy, meat, fish, and whole grains. Deficiency is rare since it's abundant in foods.",
  [NID.POTASSIUM]:
    "Major electrolyte that regulates fluid balance, nerve signals, and muscle contractions including heartbeat. The adequate intake is 2,600-3,400mg/day — most people fall short. Found in bananas, potatoes, beans, and leafy greens. High intake may help lower blood pressure.",
  [NID.SODIUM]:
    "Essential electrolyte for fluid balance, nerve impulses, and muscle function. However, most people consume 2-3x the recommended limit of 2,300mg/day, mostly from processed and restaurant foods. Excess intake is strongly linked to high blood pressure and cardiovascular disease.",
  [NID.ZINC]:
    "Supports immune function, wound healing, taste/smell, protein synthesis, and cell division. Found in meat, shellfish (especially oysters), legumes, and seeds. Deficiency impairs immune response and slows wound healing. Vegetarians may need up to 50% more due to lower bioavailability.",
  [NID.COPPER]:
    "Trace mineral essential for iron metabolism, connective tissue formation, and antioxidant defense (via superoxide dismutase). Found in shellfish, nuts, seeds, organ meats, and dark chocolate. Works closely with iron — deficiency can mimic iron-deficiency anemia.",
  [NID.MANGANESE]:
    "Trace mineral involved in bone formation, blood clotting, metabolism, and antioxidant defense. Found in whole grains, nuts, tea, legumes, and pineapple. Deficiency is very rare. Excess from contaminated water (not food) can cause neurological issues.",
  [NID.SELENIUM]:
    "Antioxidant trace mineral critical for thyroid hormone metabolism, DNA synthesis, and reproductive health. Just 1-2 Brazil nuts provides a full day's needs. Also found in seafood, meat, and eggs. Soil content varies by region, affecting food levels.",
  [NID.IODINE]:
    "Essential for thyroid hormone production (T3 and T4), which regulate metabolism and development. Found in iodized salt, seaweed, dairy, eggs, and seafood. Deficiency causes goiter and, during pregnancy, impairs fetal brain development. Salt iodization has made severe deficiency rare in most developed countries.",
  [NID.WATER]:
    "Essential for every body function. Makes up 60% of body weight. Regulates temperature, transports nutrients, cushions organs, and removes waste. Needs vary but ~2.7-3.7L/day from all sources (food + drinks) is typical. Thirst is a late indicator — drink consistently throughout the day.",
  [NID.ALCOHOL]:
    "Provides 7 calories per gram but no essential nutrients. Metabolized primarily by the liver at a fixed rate (~1 drink/hour). Even moderate intake affects sleep quality, recovery, and nutrient absorption. The latest research suggests no amount is truly 'safe' for health.",
  [NID.CAFFEINE]:
    "Stimulant that blocks adenosine receptors, reducing drowsiness and improving focus. Found in coffee, tea, chocolate, and energy drinks. Half-life is 3-7 hours. Up to 400mg/day is generally safe for adults. Can improve exercise performance but may disrupt sleep if consumed late.",
  [NID.CHOLINE]:
    "Essential nutrient for liver function, brain development, nerve signaling, and fat transport. Often grouped with B vitamins. Found in eggs (1 egg = 25% of needs), liver, meat, and soybeans. Many adults don't meet the adequate intake. Important during pregnancy for fetal brain development.",
  [NID.BETA_CAROTENE]:
    "Orange plant pigment and the most important provitamin A carotenoid — your body converts it to vitamin A as needed, preventing toxicity. Powerful antioxidant. Found in carrots, sweet potatoes, pumpkin, cantaloupe, and dark leafy greens. Absorption increases when cooked with fat.",
  [NID.ALPHA_CAROTENE]:
    "Carotenoid that converts to vitamin A at about half the rate of beta-carotene. Antioxidant associated with reduced risk of chronic disease in population studies. Found in carrots, pumpkin, winter squash, and green beans.",
  [NID.LYCOPENE]:
    "Red pigment and potent antioxidant. Unlike other carotenoids, it is NOT converted to vitamin A. Associated with prostate health and cardiovascular benefits. Found in tomatoes (especially cooked/processed), watermelon, and pink grapefruit. Absorption increases dramatically with cooking and fat.",
  [NID.LUTEIN_ZEAXANTHIN]:
    "Carotenoids that accumulate in the retina, forming macular pigment that protects eyes from harmful blue light and oxidative damage. Associated with reduced risk of age-related macular degeneration. Found in kale, spinach, egg yolks, and corn. Best absorbed with dietary fat.",
  [NID.RETINOL]:
    "Preformed vitamin A from animal sources — directly usable by the body without conversion. Essential for vision (especially in low light), immune function, and skin cell turnover. Found in liver, dairy, fish, and eggs. Unlike beta-carotene, excess retinol from supplements can be toxic.",
  [NID.THEOBROMINE]:
    "Mild stimulant chemically related to caffeine, with about 1/10th the potency. Has a longer duration and gentler effect. Also a mild vasodilator and diuretic. Found primarily in cocoa and chocolate — dark chocolate has the highest concentration.",
  [NID.EPA]:
    "Eicosapentaenoic acid — an omega-3 fatty acid with potent anti-inflammatory effects. Supports cardiovascular health by reducing triglycerides and blood pressure. Found in fatty fish (salmon, mackerel, sardines) and algae supplements. The body can convert ALA to EPA, but inefficiently (<10%).",
  [NID.DHA]:
    "Docosahexaenoic acid — an omega-3 fatty acid critical for brain structure (makes up 40% of brain polyunsaturated fats) and retinal function. Essential during pregnancy and infancy for neural development. Found in fatty fish and algae. The body converts ALA to DHA very poorly (<5%).",
  [NID.PUFA_18_3]:
    "Alpha-linolenic acid (ALA) — an essential omega-3 your body cannot make. The plant-based omega-3 found in flaxseed, chia seeds, hemp seeds, and walnuts. Your body can convert ALA to EPA and DHA, but the conversion rate is very low (2-10%). Important for cell membranes and inflammation regulation.",
  [NID.PUFA_18_2]:
    "Linoleic acid — an essential omega-6 fatty acid your body cannot make. The most consumed polyunsaturated fat in Western diets. Found in vegetable oils (soybean, corn, sunflower), nuts, and seeds. Important for skin barrier function and cell structure. Some researchers suggest modern diets have too much relative to omega-3.",
  [NID.MUFA_18_1]:
    "Oleic acid — the primary monounsaturated fat in olive oil, comprising 55-83% of extra virgin olive oil. A cornerstone of the Mediterranean diet, associated with reduced cardiovascular disease, better insulin sensitivity, and lower inflammation. Also found in avocados, almonds, and macadamia nuts.",
  [NID.STARCH]:
    "Complex carbohydrate made of long glucose chains. Found in grains, potatoes, legumes, and root vegetables. Digests more slowly than simple sugars, providing sustained energy. Resistant starch (in cooled potatoes, green bananas) acts like fiber and feeds beneficial gut bacteria.",
  [NID.SUCROSE]:
    "Table sugar — a disaccharide of glucose + fructose. Found naturally in sugar cane, sugar beets, fruits, and some vegetables. During digestion, it's split into its two components. The WHO recommends limiting added sugars (including sucrose) to less than 10% of daily calories.",
  [NID.GLUCOSE]:
    "The body's primary fuel and the form of sugar measured in blood. Your brain uses ~120g/day. Found in fruits, honey, and produced from digesting all carbohydrates. Blood glucose is tightly regulated by insulin and glucagon. Sustained high levels lead to insulin resistance over time.",
  [NID.FRUCTOSE]:
    "Fruit sugar — metabolized primarily by the liver, unlike glucose which all cells can use. Found naturally in fruit and honey. In whole fruit, fiber slows absorption. High intake from added sugars (HFCS, table sugar) can contribute to fatty liver, insulin resistance, and elevated triglycerides.",
  [NID.LACTOSE]:
    "Milk sugar — a disaccharide of glucose + galactose. The primary carbohydrate in mammalian milk. Requires the enzyme lactase to digest. About 65% of adults worldwide have reduced lactase production after childhood (lactose intolerance), most commonly in East Asian, West African, and Mediterranean populations.",
  [NID.FIBER_SOLUBLE]:
    "Dissolves in water to form a viscous gel. Slows gastric emptying, improves blood sugar control, and lowers LDL cholesterol by binding bile acids. Found in oats, barley, beans, lentils, apples, and citrus. Fermented by gut bacteria to produce beneficial short-chain fatty acids.",
  [NID.FIBER_INSOLUBLE]:
    "Does not dissolve in water. Adds bulk to stool, speeds transit through the gut, and promotes regularity. Found in whole wheat, bran, nuts, vegetables, and the skins of fruits. Less fermented by gut bacteria than soluble fiber. Helps prevent constipation and may reduce diverticular disease risk.",
  [NID.TRYPTOPHAN]:
    "Essential amino acid and precursor to serotonin (mood, sleep regulation) and melatonin (circadian rhythm). Also converted to niacin (B3). Found in turkey, chicken, dairy, eggs, nuts, and seeds. Despite the myth, turkey doesn't cause more drowsiness than other protein sources — carb-heavy meals do.",
  [NID.THREONINE]:
    "Essential amino acid important for collagen, elastin, tooth enamel, and immune antibodies (immunoglobulins). Also supports fat metabolism in the liver and gut barrier integrity. Found in meat, dairy, eggs, and some grains. One of the first limiting amino acids in wheat-based diets.",
  [NID.ISOLEUCINE]:
    "One of three branched-chain amino acids (BCAAs). Supports muscle recovery, energy production during exercise, and immune function. Also involved in hemoglobin synthesis and blood sugar regulation. Found in meat, fish, dairy, eggs, and legumes.",
  [NID.LEUCINE]:
    "The most anabolic of the three BCAAs and the primary trigger for muscle protein synthesis via the mTOR pathway. Critical for muscle building and recovery. Found in meat, dairy (especially whey), eggs, and soybeans. ~2-3g per meal is the threshold to maximally stimulate muscle synthesis.",
  [NID.LYSINE]:
    "Essential amino acid critical for collagen synthesis, calcium absorption, immune function, and carnitine production (fat transport). Often the limiting amino acid in grain-based diets. Found abundantly in meat, fish, dairy, and eggs. Vegans should combine grains with legumes for completeness.",
  [NID.METHIONINE]:
    "Sulfur-containing essential amino acid. Precursor to cysteine, taurine, and S-adenosylmethionine (SAMe) — a key methyl donor for DNA, proteins, and neurotransmitters. Important for detoxification and antioxidant defense. Found in eggs, meat, fish, and Brazil nuts.",
  [NID.PHENYLALANINE]:
    "Essential amino acid and precursor to tyrosine, which in turn produces dopamine, norepinephrine, adrenaline, and melanin. Found in most protein-rich foods. People with phenylketonuria (PKU) cannot metabolize it and must strictly limit intake — hence the warning on aspartame-containing products.",
  [NID.VALINE]:
    "One of three branched-chain amino acids (BCAAs). Supports muscle growth, tissue repair, and energy production. Competes with tryptophan for brain uptake, which may influence mood and fatigue. Found in meat, dairy, soy, mushrooms, and peanuts.",
  [NID.HISTIDINE]:
    "Essential amino acid and precursor to histamine (immune response, gastric acid, neurotransmission). Also a component of hemoglobin and carnosine (muscle buffer). Found in meat, fish, dairy, and whole grains. Important for growth and tissue repair, especially in children.",
  [NID.ALANINE]:
    "Non-essential amino acid your body can produce. Major player in the glucose-alanine cycle — muscles release alanine during exercise, which the liver converts to glucose for energy. Also supports immune function. Found in meat, poultry, fish, eggs, and dairy.",
  [NID.ARGININE]:
    "Conditionally essential — your body makes it, but needs increase during stress, illness, or growth. Precursor to nitric oxide, which dilates blood vessels and improves blood flow. Supports wound healing and immune function. Found in nuts, seeds, meat, and legumes.",
  [NID.ASPARTIC_ACID]:
    "Non-essential amino acid involved in the urea cycle (ammonia detoxification), energy production via the citric acid cycle, and neurotransmission. Also used in biosynthesis of other amino acids. Found in meat, sprouted seeds, oat flakes, and asparagus.",
  [NID.GLUTAMIC_ACID]:
    "Most abundant amino acid in the brain and a major excitatory neurotransmitter. Precursor to GABA (the brain's main inhibitory neurotransmitter). Responsible for umami (savory) flavor as MSG. Found in tomatoes, parmesan cheese, soy sauce, seaweed, and most protein-rich foods.",
  [NID.GLYCINE]:
    "The simplest and smallest amino acid. Major component of collagen (~33%). Important for creatine synthesis, bile salt production, glutathione (antioxidant), and sleep quality. Research suggests 3g before bed may improve sleep. Found in bone broth, gelatin, meat, and fish skin.",
  [NID.PROLINE]:
    "Non-essential amino acid and key component of collagen — critical for skin elasticity, joint health, and wound healing. Also supports gut lining integrity. Found in bone broth, gelatin, dairy, meat, and cabbage. Works synergistically with vitamin C for collagen synthesis.",
  [NID.SERINE]:
    "Non-essential amino acid involved in brain function (precursor to phospholipids and neurotransmitters), immune response, and fat/fatty acid metabolism. Also important for muscle growth. Found in eggs, dairy, soy, nuts, and meat. D-serine acts as a co-agonist of NMDA receptors in the brain.",
  [NID.TYROSINE]:
    "Conditionally essential — made from phenylalanine but may be needed from diet during stress. Direct precursor to thyroid hormones (T3, T4), dopamine, norepinephrine, adrenaline, and melanin. Found in cheese, soy, meat, fish, and eggs. May support cognitive performance under stress.",
};

export function nutrientDescription(nutrientId: string): string {
  return DESCRIPTIONS[nutrientId] ?? "No description available.";
}
