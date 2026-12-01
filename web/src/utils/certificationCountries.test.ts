import { describe, expect, it } from "vitest";
import { certificationCountryOptions } from "./certificationCountries";

describe("certificationCountryOptions", () => {
  it("puts the US first and names countries in the user's language", () => {
    const options = certificationCountryOptions("US", "en");
    expect(options[0]).toEqual({ code: "US", label: "United States (US)" });
    expect(options.find((o) => o.code === "SE")?.label).toBe("Sweden (SE)");
  });

  it("keeps a saved country that is not in the list", () => {
    const options = certificationCountryOptions("BR", "en");
    expect(options.at(-1)?.code).toBe("BR");
  });
});
