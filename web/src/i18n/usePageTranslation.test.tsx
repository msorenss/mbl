import { createSignal, Show } from "solid-js";
import { render } from "solid-js/web";
import { expect, it, vi } from "vitest";
import { usePageTranslation } from "./usePageTranslation";

vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "sv" }) }));

it("translates a page outside the layout, also texts that come later", async () => {
  const [more, setMore] = createSignal(false);
  const root = document.createElement("div");
  document.body.append(root);
  const dispose = render(() => {
    usePageTranslation();
    return (
      <>
        <button type="button">Forgot password?</button>
        <Show when={more()}>
          <p>Sign-in failed. Check your credentials and authentication code.</p>
        </Show>
      </>
    );
  }, root);
  await expect.poll(() => root.querySelector("button")?.textContent).toBe("Glömt lösenordet?");
  setMore(true);
  await expect.poll(() => root.querySelector("p")?.textContent).not.toContain("Sign-in failed");
  dispose();
  root.remove();
});
