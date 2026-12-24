import { createSignal, For, type JSX, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Button, StatusPill } from "./ui";

type Settings = Required<components["schemas"]["LdapSettings"]>;
type Problem = components["schemas"]["LdapProblem"];
type TestResult = components["schemas"]["LdapTestResult"];
type Account = components["schemas"]["LdapAccount"];
type Named = { id: number; name: string };

const STORED = "<set>";

const BLANK: Settings = {
  enabled: false,
  url: "",
  startTls: false,
  caCertificate: "",
  bindDn: "",
  bindPassword: null,
  baseDn: "",
  userFilter: "(uid={username})",
  dnTemplate: "",
  usernameAttribute: "uid",
  displayNameAttribute: "cn",
  emailAttribute: "mail",
  groupAttribute: "memberOf",
  groupFilter: "",
  groupBaseDn: "",
  allowedGroups: [],
  adminGroups: [],
  autoCreate: false,
  linkByEmail: false,
  libraryIds: [],
  linkedAccounts: 0,
};

/** What stops a sign-in, in plain words. */
const PROBLEM_TEXT: Record<Problem, string> = {
  connect: "MBL cannot connect to the directory. Check the address and that the server is running.",
  timeout: "The directory did not answer in time.",
  certificate:
    "The directory's certificate is not accepted. Check the name in the address, or paste the CA certificate.",
  encryption: "The connection to the directory could not be encrypted.",
  protocol: "Something other than an LDAP directory answered at this address.",
  serviceAccount: "The directory refused the service account. Check its DN and password.",
  search:
    "The directory refused the search. Check the base DN, the filter and what the service account may read.",
  userNotFound: "Nobody in the directory matches that user name.",
  severalUsers: "More than one person matches that user name. Make the user filter narrower.",
  password: "The directory refused the person's password.",
  notAllowed: "The person is not in any of the allowed groups.",
  noAccount: "The person has no MBL account, and new accounts are off.",
  nameTaken:
    "An MBL account that is not tied to the directory already has this name. If it is the same person, tie them together below.",
};

/** One group per line: a group's DN has commas in it. */
const lines = (raw: string) =>
  raw
    .split("\n")
    .map((s) => s.trim())
    .filter(Boolean);

const errorText = (value: unknown, fallback: string) =>
  (value as { error?: { message?: string } } | undefined)?.error?.message?.replace(
    /^[a-z_ ]+:\s*/,
    "",
  ) || fallback;

const small = { "font-size": "var(--font-size-xs)", color: "var(--text-muted)" } as const;
const plain = { margin: 0, "font-size": "var(--font-size-sm)" } as const;

function Field(props: { label: string; hint?: string; children: JSX.Element }) {
  return (
    <label style={{ display: "grid", gap: "4px", "align-content": "start" }}>
      <span style={{ "font-size": "var(--font-size-xs)", "font-weight": "600" }}>
        {props.label}
      </span>
      {props.children}
      <Show when={props.hint}>
        <span style={small}>{props.hint}</span>
      </Show>
    </label>
  );
}

function Toggle(props: { on: boolean; set: (on: boolean) => void; children: JSX.Element }) {
  return (
    <label style={{ display: "flex", gap: "8px", "align-items": "center" }}>
      <input
        type="checkbox"
        class="mbl-switch"
        checked={props.on}
        onChange={(e) => props.set(e.currentTarget.checked)}
      />
      <span>{props.children}</span>
    </label>
  );
}

/** Server settings → Users & sign-in: an LDAP directory. */
export default function LdapSettings() {
  const [form, setForm] = createSignal<Settings>(BLANK);
  const [stored, setStored] = createSignal(false);
  const [byTemplate, setByTemplate] = createSignal(false);
  const [libraries, setLibraries] = createSignal<Named[]>([]);
  const [users, setUsers] = createSignal<Named[]>([]);
  const [accounts, setAccounts] = createSignal<Account[]>([]);
  const [error, setError] = createSignal("");
  const [saved, setSaved] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [testName, setTestName] = createSignal("");
  const [testPassword, setTestPassword] = createSignal("");
  const [result, setResult] = createSignal<TestResult | string>();
  const [tieUser, setTieUser] = createSignal("");
  const [tieName, setTieName] = createSignal("");
  const [tieError, setTieError] = createSignal("");

  const apply = (data: components["schemas"]["LdapSettings"]) => {
    const settings = { ...BLANK, ...data };
    setForm(settings);
    setStored(settings.url !== "");
    setByTemplate(settings.dnTemplate !== "");
  };
  const loadAccounts = async () => {
    const res = await client.GET("/api/v1/system/ldap/accounts").catch(() => undefined);
    setAccounts(res?.data ?? []);
  };

  onMount(async () => {
    const [settings, libs, people] = await Promise.all([
      client.GET("/api/v1/system/ldap").catch(() => undefined),
      client.GET("/api/v1/libraries").catch(() => undefined),
      client.GET("/api/v1/users").catch(() => undefined),
      loadAccounts(),
    ]);
    if (settings?.data) apply(settings.data);
    setLibraries((libs?.data ?? []).map((l) => ({ id: l.id, name: l.name })));
    setUsers((people?.data ?? []).map((u) => ({ id: u.id, name: u.username })));
  });

  const update = (patch: Partial<Settings>) => {
    setSaved(false);
    setForm((f) => ({ ...f, ...patch }));
  };
  /** What is sent: only the chosen way of finding people. */
  const body = (): Settings => ({ ...form(), dnTemplate: byTemplate() ? form().dnTemplate : "" });
  const passwordStored = () => form().bindPassword === STORED;
  const unencrypted = () => /^ldap:/i.test(form().url.trim()) && !form().startTls;
  const untied = () => users().filter((u) => !accounts().some((a) => a.userId === u.id));

  const save = async () => {
    setBusy(true);
    setError("");
    setSaved(false);
    const res = await client.PUT("/api/v1/system/ldap", { body: body() }).catch(() => undefined);
    setBusy(false);
    if (res?.data) {
      apply(res.data);
      setSaved(true);
    } else {
      setError(errorText(res?.error, "Could not save the directory."));
    }
  };

  const test = async () => {
    setBusy(true);
    setResult(undefined);
    const res = await client
      .POST("/api/v1/system/ldap/test", {
        body: { settings: body(), username: testName(), password: testPassword() },
      })
      .catch(() => undefined);
    setBusy(false);
    setResult(res?.data ?? errorText(res?.error, "The test could not be run."));
  };

  const remove = async () => {
    if (!window.confirm("Remove the directory? The accounts tied to it then need an MBL password."))
      return;
    const res = await client.DELETE("/api/v1/system/ldap").catch(() => undefined);
    if (!res?.response.ok) {
      setError(errorText(res?.error, "Could not remove the directory."));
      return;
    }
    apply(BLANK);
    setResult(undefined);
    await loadAccounts();
  };

  const tie = async () => {
    setTieError("");
    const res = await client
      .PUT("/api/v1/system/ldap/accounts/{id}", {
        params: { path: { id: Number(tieUser()) } },
        body: { directoryName: tieName() },
      })
      .catch(() => undefined);
    if (res?.data) {
      setAccounts(res.data);
      setTieUser("");
      setTieName("");
    } else {
      setTieError(errorText(res?.error, "Could not tie the account."));
    }
  };

  const untie = async (account: Account) => {
    if (
      !window.confirm(
        `Untie ${account.username} from the directory? The account then needs its MBL password.`,
      )
    )
      return;
    const res = await client
      .DELETE("/api/v1/system/ldap/accounts/{id}", {
        params: { path: { id: account.userId } },
      })
      .catch(() => undefined);
    setTieError(res?.response.ok ? "" : errorText(res?.error, "Could not untie the account."));
    await loadAccounts();
  };

  const input = (
    key: { [K in keyof Settings]: Settings[K] extends string ? K : never }[keyof Settings],
    placeholder = "",
  ) => (
    <input
      value={form()[key]}
      placeholder={placeholder}
      autocomplete="off"
      autocapitalize="none"
      spellcheck={false}
      onInput={(e) => update({ [key]: e.currentTarget.value })}
    />
  );
  const groups = (key: "allowedGroups" | "adminGroups") => (
    <textarea
      rows={2}
      spellcheck={false}
      value={form()[key].join("\n")}
      onChange={(e) => update({ [key]: lines(e.currentTarget.value) })}
    />
  );

  return (
    <section class="mbl-card-section" style={{ display: "grid", gap: "14px" }}>
      <h2 style={{ margin: 0 }}>
        User directory (LDAP){" "}
        <Show when={stored()}>
          <StatusPill tone={form().enabled ? "ok" : "neutral"}>
            {form().enabled ? "On" : "Off"}
          </StatusPill>
        </Show>
      </h2>
      <p style={{ ...plain, color: "var(--text-secondary)" }}>
        People sign in with their name and password from OpenLDAP, lldap, FreeIPA, Active Directory
        or another LDAP directory, in the web and in every app. MBL's own accounts keep working when
        the directory is down.
      </p>
      <p style={plain}>
        <a
          href="https://github.com/msorenss/mbl/blob/main/docs/book/src/ldap.md"
          target="_blank"
          rel="noreferrer"
        >
          Step-by-step setup for each directory (handbook)
        </a>
      </p>

      <Field label="Address" hint="An encrypted ldaps:// address, or ldap:// with StartTLS.">
        {input("url", "ldaps://ldap.example.com")}
      </Field>
      <Show when={/^ldap:/i.test(form().url.trim())}>
        <Toggle on={form().startTls} set={(startTls) => update({ startTls })}>
          Encrypt the connection with StartTLS
        </Toggle>
      </Show>
      <Show when={unencrypted()}>
        <p role="alert" style={plain}>
          Not encrypted: everyone's passwords can be read on the network. This is only allowed for a
          directory on the home network.
        </p>
      </Show>
      <Show when={!unencrypted()}>
        <Field
          label="CA certificate (PEM)"
          hint="Only needed when the directory has a certificate of its own making. MBL then trusts nothing else."
        >
          <textarea
            rows={3}
            spellcheck={false}
            placeholder="-----BEGIN CERTIFICATE-----"
            value={form().caCertificate}
            onInput={(e) => update({ caCertificate: e.currentTarget.value })}
          />
        </Field>
      </Show>

      <Field label="How MBL finds people">
        <select
          value={byTemplate() ? "template" : "search"}
          onChange={(e) => {
            setSaved(false);
            setByTemplate(e.currentTarget.value === "template");
          }}
        >
          <option value="search">Search with a service account</option>
          <option value="template">Build the DN from the user name</option>
        </select>
      </Field>
      <Show
        when={!byTemplate()}
        fallback={
          <Field label="DN template" hint="For a directory with all people in one place.">
            {input("dnTemplate", "uid={username},ou=people,dc=example,dc=com")}
          </Field>
        }
      >
        <div class="mbl-card-grid" style={{ gap: "10px" }}>
          <Field label="Service account (DN)">
            {input("bindDn", "cn=mbl,ou=services,dc=example,dc=com")}
          </Field>
          <Field
            label="Service account password"
            hint={passwordStored() ? "Stored. Type a new one to replace it." : undefined}
          >
            <input
              type="password"
              autocomplete="new-password"
              value={passwordStored() ? "" : (form().bindPassword ?? "")}
              placeholder={passwordStored() ? "••••••••" : ""}
              onInput={(e) => update({ bindPassword: e.currentTarget.value })}
            />
          </Field>
          <Field label="Base DN" hint="Where MBL searches for people.">
            {input("baseDn", "dc=example,dc=com")}
          </Field>
          <Field label="User filter" hint="Must match exactly one person.">
            {input("userFilter", "(uid={username})")}
          </Field>
        </div>
      </Show>

      <details>
        <summary>Attributes, groups and new accounts</summary>
        <div style={{ display: "grid", gap: "10px", "margin-top": "10px" }}>
          <div class="mbl-card-grid" style={{ gap: "10px" }}>
            <Field label="User name attribute">{input("usernameAttribute")}</Field>
            <Field label="Display name attribute">{input("displayNameAttribute")}</Field>
            <Field label="Email attribute">{input("emailAttribute")}</Field>
            <Field label="Group attribute" hint="Lists a person's groups on the person.">
              {input("groupAttribute")}
            </Field>
            <Field
              label="Group filter"
              hint="Finds a person's groups when the person's entry does not list them."
            >
              {input("groupFilter", "(member={dn})")}
            </Field>
            <Field label="Base DN for groups" hint="Empty: the same as for people.">
              {input("groupBaseDn")}
            </Field>
          </div>
          <Field
            label="Allowed groups"
            hint="One per line: a group's name or its full DN. Empty: everyone MBL finds may sign in."
          >
            {groups("allowedGroups")}
          </Field>
          <Field
            label="Administrator groups"
            hint="One per line. When set, members are administrators and other people from the directory are not, at every sign-in. The last administrator is never demoted."
          >
            {groups("adminGroups")}
          </Field>
          <Toggle on={form().linkByEmail} set={(linkByEmail) => update({ linkByEmail })}>
            Use the MBL account with the same confirmed email (never an administrator's)
          </Toggle>
          <Toggle on={form().autoCreate} set={(autoCreate) => update({ autoCreate })}>
            Make an MBL account the first time someone signs in
          </Toggle>
          <Show when={form().autoCreate && libraries().length > 0}>
            <fieldset style={{ border: "none", padding: 0, display: "grid", gap: "6px" }}>
              <legend style={{ "font-size": "var(--font-size-xs)", "font-weight": "600" }}>
                Libraries for new accounts (none ticked: all)
              </legend>
              <For each={libraries()}>
                {(lib) => (
                  <label style={{ display: "flex", gap: "8px" }}>
                    <input
                      type="checkbox"
                      checked={form().libraryIds.includes(lib.id)}
                      onChange={(e) =>
                        update({
                          libraryIds: e.currentTarget.checked
                            ? [...form().libraryIds, lib.id]
                            : form().libraryIds.filter((id) => id !== lib.id),
                        })
                      }
                    />
                    <span translate="no">{lib.name}</span>
                  </label>
                )}
              </For>
            </fieldset>
          </Show>
        </div>
      </details>

      <Toggle on={form().enabled} set={(enabled) => update({ enabled })}>
        Let people sign in through the directory
      </Toggle>
      <div style={{ display: "flex", gap: "10px", "flex-wrap": "wrap" }}>
        <Button disabled={busy()} onClick={() => void save()}>
          Save
        </Button>
        <Show when={stored()}>
          <Button variant="secondary" disabled={busy()} onClick={() => void remove()}>
            Remove
          </Button>
        </Show>
      </div>
      <Show when={saved()}>
        <p role="status" style={plain}>
          Saved.
        </p>
      </Show>
      <Show when={error()}>
        <p role="alert" style={plain}>
          {error()}
        </p>
      </Show>

      <h3 class="mbl-section-title">Test the directory</h3>
      <p style={small}>
        Tries the settings above, also before they are saved, and changes nothing. With a user name
        MBL looks the person up too, and with a password it tries to sign in as them.
      </p>
      <div style={{ display: "flex", gap: "10px", "flex-wrap": "wrap", "align-items": "end" }}>
        <Field label="User name (optional)">
          <input
            value={testName()}
            autocomplete="off"
            autocapitalize="none"
            spellcheck={false}
            onInput={(e) => setTestName(e.currentTarget.value)}
          />
        </Field>
        <Field label="Password (optional)">
          <input
            type="password"
            autocomplete="new-password"
            value={testPassword()}
            onInput={(e) => setTestPassword(e.currentTarget.value)}
          />
        </Field>
        <Button variant="secondary" disabled={busy()} onClick={() => void test()}>
          Test
        </Button>
      </div>
      <Show when={result()}>
        {(r) => (
          <Show
            when={typeof r() !== "string" && (r() as TestResult)}
            fallback={
              <p role="alert" style={plain}>
                {r() as string}
              </p>
            }
          >
            {(tested) => <Tested result={tested()} />}
          </Show>
        )}
      </Show>

      <Show when={stored()}>
        <h3 class="mbl-section-title">Accounts tied to the directory</h3>
        <p style={small}>
          A tied account signs in with the directory's password. Tie an account that already exists
          so the person keeps their history and lists.
        </p>
        <For each={accounts()}>
          {(a) => (
            <div
              style={{ display: "flex", gap: "10px", "flex-wrap": "wrap", "align-items": "center" }}
            >
              <strong translate="no">{a.username}</strong>
              <span translate="no" style={{ ...small, "overflow-wrap": "anywhere" }}>
                {a.dn}
              </span>
              <Button variant="secondary" onClick={() => void untie(a)}>
                Untie
              </Button>
            </div>
          )}
        </For>
        <div style={{ display: "flex", gap: "10px", "flex-wrap": "wrap", "align-items": "end" }}>
          <Field label="MBL account">
            <select
              translate="no"
              value={tieUser()}
              onChange={(e) => setTieUser(e.currentTarget.value)}
            >
              <option value="">–</option>
              <For each={untied()}>{(u) => <option value={u.id}>{u.name}</option>}</For>
            </select>
          </Field>
          <Field label="User name in the directory">
            <input
              value={tieName()}
              autocomplete="off"
              autocapitalize="none"
              spellcheck={false}
              onInput={(e) => setTieName(e.currentTarget.value)}
            />
          </Field>
          <Button
            variant="secondary"
            disabled={!tieUser() || !tieName().trim()}
            onClick={() => void tie()}
          >
            Tie account
          </Button>
        </div>
        <Show when={tieError()}>
          <p role="alert" style={plain}>
            {tieError()}
          </p>
        </Show>
      </Show>
    </section>
  );
}

/** What a test found, and whether the person could sign in. */
function Tested(props: { result: TestResult }) {
  const person = () => props.result.person;
  return (
    <div
      role={props.result.problem ? "alert" : "status"}
      style={{ display: "grid", gap: "4px", "font-size": "var(--font-size-sm)" }}
    >
      <Show
        when={props.result.problem}
        fallback={
          <span>
            {!person()
              ? "MBL can use the directory."
              : person()?.passwordChecked
                ? "The person can sign in."
                : "The person was found. The password was not tried."}
          </span>
        }
      >
        {(problem) => <span>{PROBLEM_TEXT[problem()]}</span>}
      </Show>
      <Show when={props.result.problem && props.result.detail}>
        <span translate="no" style={{ ...small, "overflow-wrap": "anywhere" }}>
          {props.result.detail}
        </span>
      </Show>
      <Show when={person()}>
        {(p) => (
          <>
            <span translate="no" style={{ ...small, "overflow-wrap": "anywhere" }}>
              {[p().displayName, p().email, p().dn].filter(Boolean).join(" · ")}
            </span>
            <Show when={p().account}>
              {(account) => (
                <span>
                  {p().newAccount
                    ? `A new MBL account is made: ${account()}`
                    : `Uses the MBL account ${account()}`}
                </span>
              )}
            </Show>
            <Show when={p().admin}>
              <span>Becomes an administrator.</span>
            </Show>
            <Show when={p().groups.length > 0}>
              <span translate="no" style={{ ...small, "overflow-wrap": "anywhere" }}>
                {p().groups.join(" · ")}
              </span>
            </Show>
          </>
        )}
      </Show>
    </div>
  );
}
