import { expect, it } from "vitest";
import { serverReason } from "./errors";

it("reads the server's explanation without the kind of error", () => {
  const from = (message: string) => serverReason({ error: { code: "x", message } });
  expect(from("validation: The password is wrong")).toBe("The password is wrong");
  expect(from("external service: No connection to x:1. Try: again")).toBe(
    "No connection to x:1. Try: again",
  );
  expect(from("Funnel: not allowed")).toBe("Funnel: not allowed");
  expect(serverReason({ message: "conflict: taken" })).toBe("taken");
  for (const nothing of [undefined, null, "text", {}, { error: {} }, { error: null }])
    expect(serverReason(nothing)).toBeUndefined();
});
