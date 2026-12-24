import { describe, expect, it } from "vitest";
// @ts-expect-error a plain script without types
import { pathData, readIcons } from "./design-export.mjs";

describe("design-export", () => {
  it("reads icons, also those that share a drawing", () => {
    const icons = readIcons(`type AppIconName = | "a" | "b" | "menu";
      case "a":
      case "b":
        return (<><rect x="1" y="2" width="3" height="4" /><path d="M1 1" /></>);
      default:
        return <path d="M4 4" />;`);
    expect([...icons.keys()]).toEqual(["a", "b", "menu"]);
    expect(icons.get("b")).toEqual([
      ["rect", { x: "1", y: "2", width: "3", height: "4" }],
      ["path", { d: "M1 1" }],
    ]);
    expect(() => readIcons('type AppIconName = | "gone";')).toThrow("gone");
  });

  it("draws every shape as a path", () => {
    expect(pathData("rect", { x: "3", y: "3", width: "8", height: "6" })).toBe("M3,3h8v6h-8z");
    expect(pathData("circle", { cx: "12", cy: "12", r: "2" })).toBe(
      "M10,12a2,2 0 1,0 4,0a2,2 0 1,0 -4,0z",
    );
    expect(() => pathData("ellipse", {})).toThrow();
  });
});
