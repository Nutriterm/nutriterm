// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, fireEvent, within } from "@testing-library/react";

const { updateProfileMock, updateNutrientTargetMock, routerRefreshMock } =
  vi.hoisted(() => ({
    updateProfileMock: vi.fn(),
    updateNutrientTargetMock: vi.fn(),
    routerRefreshMock: vi.fn(),
  }));

vi.mock("./actions", async () => {
  const actual =
    await vi.importActual<typeof import("./actions")>("./actions");
  return {
    ...actual,
    updateProfile: updateProfileMock,
  };
});

vi.mock("../nutrients/actions", () => ({
  updateNutrientTarget: updateNutrientTargetMock,
}));

vi.mock("next/navigation", () => ({
  useRouter: () => ({ refresh: routerRefreshMock }),
}));

import ProfileForm, { type MacroTarget } from "./ProfileForm";
import { ProfileView, type ProfileViewProps } from "./ProfileView";
import type { ProfileData } from "./actions";

const MACRO_TARGETS: MacroTarget[] = [
  {
    id: "1003",
    name: "Protein",
    unit: "g",
    defaultRda: 56,
    defaultUl: null,
    currentRda: 56,
    currentUl: null,
  },
  {
    id: "1005",
    name: "Carbohydrate",
    unit: "g",
    defaultRda: 275,
    defaultUl: null,
    currentRda: 275,
    currentUl: null,
  },
  {
    id: "1004",
    name: "Total Fat",
    unit: "g",
    defaultRda: 78,
    defaultUl: null,
    currentRda: 78,
    currentUl: null,
  },
];

function renderForm(
  initial: ProfileData,
  latestWeight: { weight: number; date: string } | null = {
    weight: 80,
    date: "2026-04-22",
  },
) {
  return render(
    <ProfileForm
      initial={initial}
      latestWeight={latestWeight}
      macroTargets={MACRO_TARGETS}
    />,
  );
}

function baseProfile(overrides: Partial<ProfileData> = {}): ProfileData {
  return {
    age: 30,
    sex: "male",
    height_cm: 180,
    activity_level: "moderate",
    weight_goal_kg_per_week: 0,
    nutrition_mode: "recommended",
    protein_pct: 30,
    carbs_pct: 40,
    fat_pct: 30,
    tef_enabled: false,
    additional_activity_kcal: 0,
    calorie_target: null,
    ...overrides,
  };
}

beforeEach(() => {
  updateProfileMock.mockReset();
  updateNutrientTargetMock.mockReset();
  routerRefreshMock.mockReset();
  updateProfileMock.mockResolvedValue({ ok: true });
  updateNutrientTargetMock.mockResolvedValue({ ok: true });
});

describe("Profile overview", () => {
  const profile: ProfileViewProps = {
    initial: baseProfile(), latestWeight: null, latestBodyFat: null,
    macroTargets: MACRO_TARGETS, bmiValue: null, bmiLabel: null, bmrValue: null,
    tdeeValue: null, budget: null, macroGrams: null,
    weightSeries: [], sleepSeries: [], bodyFatSeries: [],
  };

  const facts = () => Object.fromEntries(screen.getAllByRole("term")
    .map(term => [term.textContent, term.nextElementSibling?.textContent]));

  it("says what is missing and shows no numbers before a weight is logged", () => {
    render(<ProfileView {...profile} />);
    expect(screen.getByText("Complete your profile and log a weight to see a budget.")).toBeInTheDocument();
    expect(facts()).toEqual({ Protein: "—", Carbs: "—", Fat: "—", BMR: "—", TDEE: "—", BMI: "—" });
    for (const link of screen.getAllByRole("link", { name: "Log in Diary" })) {
      expect(link).toHaveAttribute("href", "/app/diary");
    }
  });

  it("uses saved BMR and TDEE, independently of the daily budget", () => {
    render(<ProfileView {...profile} bmrValue={1500} tdeeValue={2500} budget={2100} bmiValue={27.34} bmiLabel="Overweight" />);
    expect(screen.getByText("2,100")).toBeInTheDocument();
    expect(facts()).toMatchObject({ BMR: "1,500 kcal60% of TDEE", TDEE: "2,500 kcal", BMI: "27.3Overweight" });
  });

  it("shows the grams each nutrition mode aims for", () => {
    const macroTargets = MACRO_TARGETS.map(target => ({ ...target, currentRda: target.defaultRda! + 10.25 }));
    const macroGrams = { protein: 153.75, carbs: 205, fat: 68.3333 };
    const seen = (nutrition_mode: string) => {
      const { unmount } = render(<ProfileView {...profile} budget={2050} macroGrams={macroGrams}
        macroTargets={macroTargets} initial={baseProfile({ nutrition_mode })} />);
      const { Protein, Carbs, Fat } = facts();
      unmount();
      return [Protein, Carbs, Fat];
    };
    expect(seen("recommended")).toEqual(["56 g", "275 g", "78 g"]);
    expect(seen("targets")).toEqual(["66.3 g", "285.3 g", "88.3 g"]);
    expect(seen("macros")).toEqual(["153.8 g", "205 g", "68.3 g"]);
  });
});

describe("ProfileForm — nutrition mode tabs", () => {
  it("defaults to Recommended and hides macro inputs", () => {
    renderForm(baseProfile());
    expect(
      screen.getByRole("button", { name: "Recommended" }),
    ).toBeInTheDocument();
    expect(screen.queryByLabelText("Protein %")).not.toBeInTheDocument();
  });

  it("switching to Targets shows the inline P/C/F target and limit editor", () => {
    renderForm(baseProfile());
    fireEvent.click(screen.getByRole("button", { name: "Targets" }));
    // Nutrient names render; macro % inputs do not.
    expect(screen.getByText("Protein")).toBeInTheDocument();
    expect(screen.getByText("Carbohydrate")).toBeInTheDocument();
    expect(screen.getByText("Total Fat")).toBeInTheDocument();
    expect(screen.queryByLabelText("Protein %")).not.toBeInTheDocument();
    expect(screen.getByLabelText("Protein target")).toHaveValue("56");
    expect(screen.getByLabelText("Protein upper limit")).toHaveValue("");
  });

  it("switching to Macros reveals the P/C/F inputs", () => {
    renderForm(baseProfile());
    fireEvent.click(screen.getByRole("button", { name: "Macros" }));
    expect(screen.getByLabelText("Protein %")).toHaveValue("30");
    expect(screen.getByLabelText("Carbs %")).toHaveValue("40");
    expect(screen.getByLabelText("Fat %")).toHaveValue("30");
    expect(screen.getByText("100% of daily calories")).toBeInTheDocument();
  });

  it("shows a warning when macro sum is not 100 (in macros mode)", () => {
    renderForm(
      baseProfile({
        nutrition_mode: "macros",
        protein_pct: 30,
        carbs_pct: 30,
        fat_pct: 30,
      }),
    );
    expect(screen.getByText("90% total · Add 10 percentage points.")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /Save profile/i }),
    ).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Protein %"), { target: { value: "45" } });
    expect(screen.getByText("105% total · Reduce by 5 percentage points.")).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Protein %"), { target: { value: "40" } });
    expect(screen.getByRole("button", { name: /Save profile/i })).toBeEnabled();
  });

  it("does not enforce macro sum outside of macros mode", () => {
    renderForm(
      baseProfile({
        nutrition_mode: "recommended",
        protein_pct: 30,
        carbs_pct: 30,
        fat_pct: 30,
      }),
    );
    expect(
      screen.getByRole("button", { name: /Save profile/i }),
    ).not.toBeDisabled();
    expect(screen.queryByText(/percentage points/)).not.toBeInTheDocument();
  });
});

describe("ProfileForm — Targets mode inline editor", () => {
  it("points to every other nutrient target", () => {
    renderForm(baseProfile({ nutrition_mode: "targets" }));
    expect(screen.getByRole("link", { name: "All nutrient targets" })).toHaveAttribute("href", "/app/nutrients");
  });

  it("calls updateNutrientTarget with the macro's USDA id on blur", async () => {
    renderForm(baseProfile({ nutrition_mode: "targets" }));
    const proteinRda = screen.getByLabelText("Protein target");
    fireEvent.change(proteinRda, { target: { value: "100" } });
    await act(async () => { fireEvent.blur(proteinRda); });
    expect(updateNutrientTargetMock).toHaveBeenCalledOnce();
    expect(updateNutrientTargetMock).toHaveBeenCalledWith({
      nutrient_id: "1003",
      rda: 100,
    });
  });

  it("sends a null rda/ul when reset button is clicked", async () => {
    const customized: MacroTarget[] = [
      {
        id: "1003",
        name: "Protein",
        unit: "g",
        defaultRda: 56,
        defaultUl: null,
        currentRda: 120, // non-default triggers the reset control
        currentUl: null,
      },
      ...MACRO_TARGETS.slice(1),
    ];
    render(
      <ProfileForm
        initial={baseProfile({ nutrition_mode: "targets" })}
        latestWeight={{ weight: 80, date: "2026-04-22" }}
        macroTargets={customized}
      />,
    );
    const reset = screen.getByLabelText(/Reset Protein to defaults/i);
    await act(async () => { fireEvent.click(reset); });
    expect(updateNutrientTargetMock).toHaveBeenCalledOnce();
    expect(updateNutrientTargetMock).toHaveBeenCalledWith({
      nutrient_id: "1003",
      rda: null,
      ul: null,
    });
  });

  it("does not call the action when the blur value matches current", async () => {
    renderForm(baseProfile({ nutrition_mode: "targets" }));
    const proteinRda = screen.getByLabelText("Protein target");
    fireEvent.blur(proteinRda);
    // Small microtask tick to let any spurious transition flush.
    await Promise.resolve();
    expect(updateNutrientTargetMock).not.toHaveBeenCalled();
  });

  it("commits on Enter keypress", async () => {
    renderForm(baseProfile({ nutrition_mode: "targets" }));
    const carbsUl = screen.getByLabelText("Carbohydrate upper limit");
    fireEvent.change(carbsUl, { target: { value: "400" } });
    await act(async () => { fireEvent.keyDown(carbsUl, { key: "Enter" }); });
    expect(updateNutrientTargetMock).toHaveBeenCalledOnce();
    expect(updateNutrientTargetMock).toHaveBeenCalledWith({
      nutrient_id: "1005",
      ul: 400,
    });
  });
});

describe("ProfileForm — weight-goal presets", () => {
  it("renders all nine preset buttons", () => {
    renderForm(baseProfile());
    const presets = within(screen.getByRole("group", { name: "Weight goal presets" })).getAllByRole("button");
    expect(presets.map(button => button.textContent)).toEqual([
      "−0.75", "−0.5", "−0.25", "−0.1", "0", "+0.1", "+0.25", "+0.5", "+0.75",
    ]);
  });

  it("clicking a preset updates the weekly change, the slider and the kcal label", () => {
    renderForm(baseProfile());
    expect(screen.getByText("Maintain")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "−0.5" }));
    expect(screen.getByLabelText("Weekly change (kg)")).toHaveValue("-0.5");
    expect(screen.getByRole("slider")).toHaveValue("-0.5");
    expect(screen.getByText("−0.5 kg / week")).toBeInTheDocument();
    expect(screen.getByText(/-550 kcal\/day deficit/i)).toBeInTheDocument();
  });

  it("keeps a custom rate, slider, numeric entry and saved value in sync", async () => {
    renderForm(baseProfile({ weight_goal_kg_per_week: -0.37 }));
    const slider = screen.getByRole("slider", { name: "Weekly weight goal" });
    const rate = screen.getByLabelText("Weekly change (kg)");
    expect(slider).toHaveValue("-0.37");
    expect(rate).toHaveValue("-0.37");
    fireEvent.change(rate, { target: { value: "0.25" } });
    expect(slider).toHaveValue("0.25");
    expect(screen.getByRole("button", { name: "+0.25" })).toHaveAttribute("aria-pressed", "true");
    fireEvent.change(slider, { target: { value: "0.32" } });
    expect(rate).toHaveValue("0.32");
    expect(slider).toHaveAttribute("aria-valuetext", "0.32 kg per week, +352 kcal/day surplus");
    expect(updateProfileMock).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: /Save profile/i }));
    await screen.findByText(/Profile saved/i);
    expect(updateProfileMock).toHaveBeenCalledWith(baseProfile({ weight_goal_kg_per_week: 0.32 }));
  });
});

describe("ProfileForm — conditional calorie target", () => {
  it("shows automatic mode without losing a previously entered custom target", () => {
    renderForm(baseProfile({ calorie_target: 2100 }));
    const input = screen.getByPlaceholderText("Auto");
    expect(input).toBeDisabled();
    expect(screen.getByText("Select Custom to set a target.")).toBeInTheDocument();
    expect(input).toHaveValue("");
    fireEvent.change(screen.getByLabelText("Activity level"), { target: { value: "custom" } });
    expect(input).toHaveValue("2100");
  });

  it("enables calorie target when activity is custom", () => {
    renderForm(baseProfile({ activity_level: "custom" }));
    const input = screen.getByLabelText("Calorie target");
    expect(input).toBeEnabled();
    expect(screen.getByText("Before logged activities. Blank or 0 is automatic.")).toBeInTheDocument();
  });

  it("saves a blank target and a zero as automatic", async () => {
    renderForm(baseProfile({ activity_level: "custom", calorie_target: 2100 }));
    for (const text of ["", "0"]) {
      fireEvent.change(screen.getByLabelText("Calorie target"), { target: { value: text } });
      fireEvent.click(screen.getByRole("button", { name: /Save profile/i }));
      await screen.findByText(/Profile saved/i);
      expect(updateProfileMock).toHaveBeenLastCalledWith(expect.objectContaining({ calorie_target: null }));
    }
  });
});

describe("ProfileForm — height unit toggle", () => {
  it("starts in cm and can swap to feet and inches", () => {
    renderForm(baseProfile({ height_cm: 180 }));
    // cm input present initially
    expect(screen.getByDisplayValue("180")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "ft / in" }));
    // 180 cm ≈ 5'11"
    const feet = screen.getByLabelText("Feet") as HTMLInputElement;
    const inches = screen.getByLabelText("Inches") as HTMLInputElement;
    expect(feet.value).toBe("5");
    expect(inches.value).toBe("11");
  });
});

describe("ProfileForm — save flow", () => {
  it("calls updateProfile with the current form values and shows success", async () => {
    renderForm(baseProfile());
    const saveBtn = screen.getByRole("button", { name: /Save profile/i });
    fireEvent.click(saveBtn);
    await screen.findByText(/Profile saved/i);
    expect(updateProfileMock).toHaveBeenCalledOnce();
    const sent = updateProfileMock.mock.calls[0][0];
    expect(sent).toMatchObject({
      age: 30,
      sex: "male",
      height_cm: 180,
      nutrition_mode: "recommended",
    });
    expect(routerRefreshMock).toHaveBeenCalledOnce();
  });

  it("surfaces the server error when updateProfile fails", async () => {
    updateProfileMock.mockResolvedValue({
      ok: false,
      error: "Height must be between 50 and 300 cm.",
    });
    renderForm(baseProfile());
    fireEvent.click(screen.getByRole("button", { name: /Save profile/i }));
    const err = await screen.findByRole("alert");
    expect(err).toHaveTextContent(/Height must be between 50 and 300 cm\./i);
    expect(routerRefreshMock).not.toHaveBeenCalled();
  });

  it("repeats what is wrong under its field, and saves nothing", () => {
    renderForm(baseProfile());
    fireEvent.change(screen.getByLabelText("Age"), { target: { value: "400" } });
    fireEvent.click(screen.getByRole("button", { name: /Save profile/i }));
    const message = "Enter your age in whole years, from 1 to 150.";
    expect(screen.getByRole("alert")).toHaveTextContent("Not saved. " + message);
    expect(screen.getByText(message, { selector: "p" }).parentElement)
      .toContainElement(screen.getByLabelText("Age"));
    expect(updateProfileMock).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Discard changes" }));
    expect(screen.getByLabelText("Age")).toHaveValue("30");
    expect(screen.queryByText(message)).not.toBeInTheDocument();
  });
});

describe("ProfileForm — latest weight reference", () => {
  const weight = () => screen.getByRole("group", { name: "Current weight" });

  it("shows the latest weight and links its date to the diary", () => {
    renderForm(baseProfile(), { weight: 82, date: "2026-04-22" });
    expect(weight()).toHaveTextContent("82.0 kg");
    expect(within(weight()).getByRole("link", { name: "Apr 22" })).toHaveAttribute("href", "/app/diary");
  });

  it("formats the date with three-letter month + unpadded day", () => {
    renderForm(baseProfile(), { weight: 75, date: "2026-01-05" });
    expect(within(weight()).getByRole("link", { name: "Jan 5" })).toBeInTheDocument();
  });

  it("points to the diary when no weight is logged", () => {
    renderForm(baseProfile(), null);
    expect(within(weight()).getByRole("link", { name: "Log in Diary" })).toHaveAttribute("href", "/app/diary");
    expect(weight()).not.toHaveTextContent("kg");
  });
});

// Every field used to render its <label> as a loose sibling, so a
// screen reader read Age, Sex, Height and the rest with no name.
describe("ProfileForm — accessible names", () => {
  it("ties each single-control field to its label", () => {
    renderForm(baseProfile({ activity_level: "custom", calorie_target: 2000 }));
    expect(screen.getByLabelText("Age")).toHaveValue("30");
    expect(screen.getByLabelText("Sex")).toHaveValue("male");
    expect(screen.getByLabelText("Activity level")).toHaveValue("custom");
    expect(screen.getByLabelText("Additional activity kcal")).toHaveValue("0");
    expect(screen.getByLabelText("Calorie target")).toHaveValue("2000");
    expect(screen.getByLabelText("Weekly change (kg)")).toHaveValue("0");
  });

  it("names the height and TEF control groups and exposes toggle state", () => {
    renderForm(baseProfile());
    const height = screen.getByRole("group", { name: "Height" });
    expect(height).toContainElement(screen.getByLabelText("Centimetres"));
    expect(screen.getByRole("button", { name: "cm" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    const tef = screen.getByRole("group", { name: "Thermic effect of food" });
    expect(tef).toContainElement(screen.getByRole("button", { name: "Off" }));
    expect(screen.getByRole("button", { name: "Off" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    expect(screen.getByRole("button", { name: "Recommended" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  });

  it("labels the macro split inputs", () => {
    renderForm(baseProfile({ nutrition_mode: "macros" }));
    expect(screen.getByLabelText("Protein %")).toHaveValue("30");
    expect(screen.getByLabelText("Carbs %")).toHaveValue("40");
    expect(screen.getByLabelText("Fat %")).toHaveValue("30");
  });
});
