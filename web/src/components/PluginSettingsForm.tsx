import { createSignal, For, Show } from "solid-js";
import { useI18n } from "../i18n";
import { Button, Switch } from "./ui";

/** A JSON Schema property as plugin manifests declare it. */
interface Property {
  type?: string;
  title?: string;
  description?: string;
  enum?: (string | number)[];
  secret?: boolean;
  minimum?: number;
  maximum?: number;
}

type Values = Record<string, unknown>;

/** Shown by the server instead of a stored secret. */
export const SECRET_PLACEHOLDER = "<set>";

/** The properties of a plugin's settings schema, in declaration order. */
export function schemaProperties(schema: unknown): [string, Property][] {
  if (!schema || typeof schema !== "object") return [];
  const props = (schema as { properties?: Record<string, Property> }).properties;
  return props && typeof props === "object" ? Object.entries(props) : [];
}

/**
 * Draws a settings form from a plugin's JSON Schema: text, number, integer, boolean and enum
 * fields. Secrets are password fields that show only whether a value is set.
 */
export default function PluginSettingsForm(props: {
  schema: unknown;
  values: Values;
  onSave: (changes: Values) => Promise<void>;
}) {
  const { t } = useI18n();
  const [draft, setDraft] = createSignal<Values>({});
  const [busy, setBusy] = createSignal(false);
  const properties = () => schemaProperties(props.schema);
  const current = (key: string) => (key in draft() ? draft()[key] : props.values[key]);
  const set = (key: string, value: unknown) => setDraft({ ...draft(), [key]: value });

  const save = async (event: Event) => {
    event.preventDefault();
    setBusy(true);
    try {
      await props.onSave(draft());
      setDraft({});
    } finally {
      setBusy(false);
    }
  };

  const field = (key: string, prop: Property) => {
    const label = prop.title || key;
    const id = `plugin-setting-${key}`;
    if (prop.type === "boolean") {
      return (
        <Switch
          checked={current(key) === true}
          onChange={(on: boolean) => set(key, on)}
          label={label}
        />
      );
    }
    if (prop.enum) {
      return (
        <label for={id} style={{ display: "grid", gap: "4px" }}>
          <span>{label}</span>
          <select
            id={id}
            value={current(key) === undefined ? "" : String(current(key))}
            onChange={(e) => {
              const raw = e.currentTarget.value;
              const option = prop.enum?.find((o) => String(o) === raw);
              set(key, raw === "" ? null : option);
            }}
          >
            <option value="">{t("Not set")}</option>
            <For each={prop.enum}>{(o) => <option value={String(o)}>{String(o)}</option>}</For>
          </select>
        </label>
      );
    }
    const numeric = prop.type === "integer" || prop.type === "number";
    const isSecret = prop.secret === true;
    const stored = props.values[key] === SECRET_PLACEHOLDER;
    return (
      <label for={id} style={{ display: "grid", gap: "4px" }}>
        <span>{label}</span>
        <input
          id={id}
          type={isSecret ? "password" : numeric ? "number" : "text"}
          autocomplete={isSecret ? "new-password" : "off"}
          min={prop.minimum}
          max={prop.maximum}
          step={prop.type === "integer" ? 1 : undefined}
          placeholder={isSecret && stored ? t("Saved — type to replace") : ""}
          value={
            isSecret
              ? ((draft()[key] as string | undefined) ?? "")
              : current(key) === undefined || current(key) === null
                ? ""
                : String(current(key))
          }
          onInput={(e) => {
            const raw = e.currentTarget.value;
            if (raw === "") set(key, isSecret && stored ? SECRET_PLACEHOLDER : null);
            else set(key, numeric ? Number(raw) : raw);
          }}
        />
        <Show when={prop.description}>
          <small style={{ color: "var(--text-secondary)" }}>{prop.description}</small>
        </Show>
      </label>
    );
  };

  return (
    <Show
      when={properties().length > 0}
      fallback={
        <p style={{ color: "var(--text-secondary)" }}>{t("This plugin has no settings.")}</p>
      }
    >
      <form onSubmit={save} style={{ display: "grid", gap: "12px" }}>
        <For each={properties()}>{([key, prop]) => field(key, prop)}</For>
        <div>
          <Button type="submit" disabled={busy() || Object.keys(draft()).length === 0}>
            {t("Save settings")}
          </Button>
        </div>
      </form>
    </Show>
  );
}
