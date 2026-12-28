// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Kitchen } from "./Kitchen";
import { Transfers } from "./Transfers";

const bridge = vi.hoisted(() => vi.fn());
vi.mock("./diary", () => ({ local: bridge }));

afterEach(() => bridge.mockReset());

async function edit(finished: number | null, nutrients: Record<string, number>, two = false) {
  const beans = { id: 1, description: "Beans", grams: two ? 100 : 1000, kcal: 120 };
  const recipe = {
    id: -1, description: "Soup", recipe: true, brand: null, unit: "bowl",
    grams: 200, servings: null, yield_grams: finished, nutrients,
    ingredients: two ? [beans, { id: 2, description: "Water", grams: 900, kcal: 0 }] : [beans],
  };
  bridge.mockImplementation(async (op: string) => {
    if (op === "kitchenIndex") return { foods: [recipe], templates: [], meals: [{ name: "Lunch", count: 0 }] };
    if (op === "kitchenItem") return recipe;
    if (op === "kitchenSave") return recipe.id;
    if (op === "search") return [beans];
    throw Error(op);
  });
  render(<Kitchen date="2031-04-22" onChanged={() => {}} onClose={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: /Soup/ }));
  fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
  return screen.getByLabelText("Calculate from ingredients");
}

it("previews cooked nutrition and keeps a weighed batch fixed across a rename", async () => {
  const auto = await edit(800, { "1008": 150 });
  expect(auto).not.toBeChecked();
  expect(screen.getByText(/800 g finished/)).toHaveTextContent("200 g per serving · 300 kcal per serving");
  fireEvent.change(screen.getByLabelText("Recipe name"), { target: { value: "Lunch soup" } });
  expect(screen.getByText(/800 g finished/)).toHaveTextContent("300 kcal per serving");
  fireEvent.click(screen.getByRole("button", { name: "Save recipe" }));
  await waitFor(() => expect(bridge).toHaveBeenCalledWith("kitchenSave", expect.objectContaining({
    id: -1, description: "Lunch soup", grams: 200, ingredients: [{ id: 1, grams: 1000 }],
  })));
  expect(await screen.findByText("Saved to your library.")).toBeInTheDocument();
});

it("uses the finished weight after editing and keeps the count when switching calculation modes", async () => {
  const auto = await edit(800, { "1008": 150 });
  fireEvent.change(screen.getByLabelText("Beans grams"), { target: { value: "1200" } });
  expect(screen.getByText(/800 g finished/)).toHaveTextContent("200 g per serving · 360 kcal per serving");
  fireEvent.click(auto);
  expect(screen.getByLabelText("Servings")).toHaveValue("4");
  expect(screen.getByText(/1200 g ingredients/)).toHaveTextContent("300 g per serving · 360 kcal per serving");
  expect(screen.getByText(/Saving will replace the recorded 800 g/)).toBeInTheDocument();
  fireEvent.click(auto);
  fireEvent.change(screen.getByLabelText("Grams per serving"), { target: { value: "100" } });
  fireEvent.click(auto);
  expect(screen.getByLabelText("Servings")).toHaveValue("8");
});

it("retains legacy nutrition until ingredients change, then explains the fallback", async () => {
  await edit(null, { "1008": 150 });
  fireEvent.change(screen.getByLabelText("Grams per serving"), { target: { value: "100" } });
  expect(screen.getByText(/1000 g ingredients/)).toHaveTextContent("150 kcal per serving");
  fireEvent.change(screen.getByLabelText("Beans grams"), { target: { value: "1200" } });
  expect(screen.getByText(/1200 g ingredients/)).toHaveTextContent("120 kcal per serving");
  expect(screen.getByText(/No finished weight was recorded/)).toBeInTheDocument();
  fireEvent.change(screen.getByLabelText("Beans grams"), { target: { value: "1000.0" } });
  expect(screen.getByText(/1000 g ingredients/)).toHaveTextContent("150 kcal per serving");
});

it("never infers missing energy from an unchanged ingredient list", async () => {
  await edit(null, {});
  expect(screen.getByText(/1000 g ingredients/)).toHaveTextContent("Energy unknown");
});

it("keeps saved nutrition when the same ingredients are added back in a different order", async () => {
  await edit(null, { "1008": 15 }, true);
  fireEvent.click(screen.getByLabelText("Remove Beans"));
  fireEvent.change(screen.getByLabelText("Ingredients"), { target: { value: "Beans" } });
  fireEvent.click(await screen.findByRole("button", { name: /Beans/ }));
  expect(screen.getByText(/1000 g ingredients/)).toHaveTextContent("30 kcal per serving");
  expect(screen.queryByText(/No finished weight was recorded/)).toBeNull();
});

it("shows a supplement by the serving and leaves it out of recipes", async () => {
  const whey = {
    id: -2, description: "Whey isolate", recipe: false, brand: null, unit: "1 serving",
    grams: 100, per_serving: true, nutrients: { "1008": 110 }, ingredients: [],
  };
  const template = { id: 1, name: "Shake", isDefault: false, items: [
    { meal: "Lunch", description: "Whey isolate", grams: 200, servings: 2 },
    { meal: "Lunch", description: "Oats", grams: 40, servings: null },
  ] };
  const day = { date: "2031-04-22", revision: "1", activities: [], meals: [{ name: "Lunch", time: null, items: [
    { id: "1", name: "Whey isolate", grams: 100, servings: 1 },
    { id: "2", name: "Oats", grams: 40, servings: null },
  ] }] };
  bridge.mockImplementation(async (op: string) => {
    if (op === "kitchenIndex") return { foods: [whey], templates: [template], meals: [{ name: "Lunch", count: 0 }] };
    if (op === "kitchenItem") return whey;
    if (op === "kitchenSave") return whey.id;
    if (op === "search") return [{ ...whey, kcal: 110 }, { id: 1, description: "Beans", kcal: 120, per_serving: false }];
    if (op === "transferDay") return day;
    if (op === "transferUndoStatus") return { label: null, redoLabel: null };
    throw Error(op);
  });
  const library = render(<Kitchen date="2031-04-22" onChanged={() => {}} onClose={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: /Whey isolate/ }));
  const servings = await screen.findByLabelText("Servings · 1 serving");
  expect(screen.getByRole("dialog")).not.toHaveTextContent(/\d g\b/);
  fireEvent.change(servings, { target: { value: "2" } });
  expect(screen.getByText("220 kcal")).toBeInTheDocument();

  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  expect(screen.getByText("Amounts per serving. Leave unknown values blank.")).toBeInTheDocument();
  expect(screen.queryByLabelText("Grams per serving")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Save food" }));
  await waitFor(() => expect(bridge).toHaveBeenCalledWith("kitchenSave", expect.objectContaining({ id: -2, grams: 100 })));

  fireEvent.click(await screen.findByRole("button", { name: /← Foods/ }));
  fireEvent.click(screen.getByRole("button", { name: "+ New recipe" }));
  fireEvent.change(screen.getByLabelText("Ingredients"), { target: { value: "e" } });
  expect(await screen.findByRole("button", { name: /Beans/ })).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /Whey isolate/ })).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: /← Foods/ }));
  fireEvent.click(screen.getByRole("button", { name: "Templates" }));
  fireEvent.click(screen.getByRole("button", { name: /Shake/ }));
  expect(screen.getByText("Whey isolate").parentElement).toHaveTextContent("2 servings");
  expect(screen.getByText("Oats").parentElement).toHaveTextContent("40 g");
  library.unmount();

  render(<Transfers date="2031-04-22" onChanged={() => {}} onClose={() => {}} />);
  expect((await screen.findByText("Whey isolate")).parentElement).toHaveTextContent("1 serving");
  expect(screen.getByText("Oats").parentElement).toHaveTextContent("40 g");
});
