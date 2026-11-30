import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import PluginSettingsForm, { SECRET_PLACEHOLDER, schemaProperties } from "./PluginSettingsForm";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
});

const schema = {
  type: "object",
  properties: {
    apiKey: { type: "string", title: "API key", secret: true },
    region: { type: "string", title: "Region", enum: ["eu", "us"] },
    limit: { type: "integer", title: "Limit", minimum: 1 },
  },
};

function mount(
  values: Record<string, unknown>,
  onSave: (changes: Record<string, unknown>) => Promise<void>,
) {
  const root = document.createElement("div");
  document.body.append(root);
  dispose = render(() => createComponent(PluginSettingsForm, { schema, values, onSave }), root);
  return root;
}

function type(input: HTMLInputElement | HTMLSelectElement, value: string) {
  input.value = value;
  input.dispatchEvent(
    new Event(input instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }),
  );
}

it("reads properties in declaration order", () => {
  expect(schemaProperties(schema).map(([key]) => key)).toEqual(["apiKey", "region", "limit"]);
  expect(schemaProperties(null)).toEqual([]);
});

it("never shows a stored secret and sends only changed values", async () => {
  const onSave = vi.fn(async () => {});
  const root = mount({ apiKey: SECRET_PLACEHOLDER, region: "eu" }, onSave);
  const key = root.querySelector<HTMLInputElement>("#plugin-setting-apiKey");
  expect(key?.type).toBe("password");
  expect(key?.value).toBe("");
  expect(key?.placeholder).not.toBe("");
  const save = root.querySelector<HTMLButtonElement>("button[type=submit]");
  expect(save?.disabled).toBe(true);

  type(root.querySelector<HTMLInputElement>("#plugin-setting-limit") as HTMLInputElement, "5");
  type(root.querySelector<HTMLSelectElement>("#plugin-setting-region") as HTMLSelectElement, "us");
  await tick();
  save?.click();
  root
    .querySelector("form")
    ?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  await tick();
  expect(onSave).toHaveBeenCalledWith({ limit: 5, region: "us" });
});

it("keeps a stored secret when its field is cleared", async () => {
  const onSave = vi.fn(async () => {});
  const root = mount({ apiKey: SECRET_PLACEHOLDER }, onSave);
  const key = root.querySelector<HTMLInputElement>("#plugin-setting-apiKey") as HTMLInputElement;
  type(key, "new-secret");
  type(key, "");
  await tick();
  root
    .querySelector("form")
    ?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  await tick();
  expect(onSave).toHaveBeenCalledWith({ apiKey: SECRET_PLACEHOLDER });
});
