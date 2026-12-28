import { expect, it } from "vitest";
import { activityIcon } from "../src/app/app/diary/DiaryIcon";

it.each([
  ["Bike commute", "bike"], ["Stationary cycling, RPM/Spin class", "bike"], ["E-bike to work", "bike"],
  ["Evening walk", "walk"], ["Easy run", "walk"], ["Treadmill, jogging, 5 mph", "walk"], ["Hiking, cross-country", "walk"],
  ["Lunchtime swim", "swim"], ["Weight lifting, vigorous effort, free weights", "lift"],
  ["Strength training with resistance bands", "lift"], ["Kettlebell swings", "lift"],
  ["Swim, bike and run", "swim"],
  ["Stretching", "pulse"], ["Yoga, Bikram (hot yoga)", "pulse"], ["Garden work", "pulse"], ["Rock climbing, bouldering", "pulse"],
  ["Trunk rotations", "pulse"], ["Skiing, downhill, light effort", "pulse"], ["", "pulse"],
])("draws %s as %s", (name, icon) => expect(activityIcon(name)).toBe(icon));
