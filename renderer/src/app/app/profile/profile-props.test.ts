import { expect, it } from "vitest";
import { profileProps } from "./profile-props";

const data = {
  profile: null, latestWeight: null, latestBodyFat: null,
  weightEntries: [], sleepEntries: [], bodyFatEntries: [],
  customTargets: [{ nutrient_id: 1005, rda: 180, ul: null }],
};

it("starts from the targets for the person's age and sex, as the diary does", () => {
  const { macroTargets } = profileProps(data, { "1003": { rda: 46, ul: null } });
  expect(macroTargets.map(target => target.defaultRda)).toEqual([46, 275, 78]);
  expect(macroTargets.map(target => target.currentRda)).toEqual([46, 180, 78]);
});
