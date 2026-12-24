import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import LdapSettings from "./LdapSettings";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const SAVED = {
  enabled: true,
  url: "ldaps://ldap.example.com",
  bindDn: "cn=mbl,dc=example,dc=com",
  bindPassword: "<set>",
  baseDn: "dc=example,dc=com",
  allowedGroups: ["cn=mbl,ou=groups,dc=example,dc=com"],
};

const show = async (settings: object = SAVED) => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => ({
    data: {
      "/api/v1/system/ldap": settings,
      "/api/v1/system/ldap/accounts": [
        { userId: 2, username: "anna", directoryName: "anna", dn: "uid=anna,dc=example" },
      ],
      "/api/v1/users": [
        { id: 1, username: "admin" },
        { id: 2, username: "anna" },
      ],
      "/api/v1/libraries": [{ id: 7, name: "Films" }],
    }[path],
    response: new Response(),
  })) as never);
  dispose = render(() => createComponent(LdapSettings, {}), document.body);
  await tick();
};
const button = (label: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === label);
const field = (label: string) =>
  [...document.querySelectorAll("label")]
    .find((l) => l.querySelector("span")?.textContent === label)
    ?.querySelector<HTMLInputElement>("input, textarea, select") as HTMLInputElement;
const type = (label: string, value: string, event = "input") => {
  const el = field(label);
  el.value = value;
  el.dispatchEvent(new Event(event, { bubbles: true }));
};
const answer = (data: unknown) => ({ data, response: new Response() }) as never;

it("keeps the stored password without showing it, and groups with commas whole", async () => {
  const put = vi.spyOn(client, "PUT").mockResolvedValue(answer(SAVED));
  await show();
  expect(field("Service account password").value).toBe("");
  expect(document.body.innerHTML).not.toContain("&lt;set&gt;");
  type("Administrator groups", "admins\n cn=Media, ou=groups,dc=example,dc=com \n\n", "change");
  button("Save")?.click();
  await tick();
  const sent = put.mock.calls[0][1] as unknown as { body: Record<string, unknown> };
  expect(sent.body).toMatchObject({
    bindPassword: "<set>",
    allowedGroups: SAVED.allowedGroups,
    adminGroups: ["admins", "cn=Media, ou=groups,dc=example,dc=com"],
  });
  expect(document.body.textContent).toContain("Saved.");
});

it("warns about an unencrypted address", async () => {
  await show();
  expect(document.querySelector('[role="alert"]')).toBeNull();
  type("Address", "ldap://192.168.1.10");
  expect(document.querySelector('[role="alert"]')?.textContent).toContain("Not encrypted");
  const startTls = [...document.querySelectorAll("label")].find((l) =>
    l.textContent?.includes("Encrypt the connection with StartTLS"),
  );
  startTls?.querySelector("input")?.click();
  expect(document.querySelector('[role="alert"]')).toBeNull();
});

it("sends a DN template only when that way is chosen", async () => {
  const put = vi.spyOn(client, "PUT").mockResolvedValue(answer(SAVED));
  await show();
  type("How MBL finds people", "template", "change");
  type("DN template", "uid={username},dc=example");
  expect(field("Base DN")).toBeUndefined();
  type("How MBL finds people", "search", "change");
  // The switches are drawn and set (the name Switch would be Solid's own component).
  expect(document.querySelectorAll("input.mbl-switch")).toHaveLength(3);
  document.querySelectorAll<HTMLInputElement>("input.mbl-switch")[1].click();
  button("Save")?.click();
  await tick();
  const sent = put.mock.calls[0][1] as unknown as { body: Record<string, unknown> };
  expect(sent.body).toMatchObject({ dnTemplate: "", linkByEmail: false, autoCreate: true });
});

it("says in plain words why a person cannot sign in", async () => {
  const person = {
    dn: "uid=bo,dc=example",
    username: "bo",
    email: "bo@example.com",
    groups: ["cn=films,dc=example"],
    passwordChecked: true,
    admin: false,
    newAccount: false,
  };
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue(answer({ problem: "notAllowed", detail: "the person's groups: x", person }));
  await show();
  type("User name (optional)", "bo");
  type("Password (optional)", "bo-secret");
  button("Test")?.click();
  await tick();
  expect(post.mock.calls[0][1]).toMatchObject({
    body: { username: "bo", password: "bo-secret", settings: { url: SAVED.url } },
  });
  const alert = document.querySelector('[role="alert"]')?.textContent;
  expect(alert).toContain("The person is not in any of the allowed groups.");
  expect(alert).toContain("cn=films,dc=example");

  post.mockResolvedValue(
    answer({ detail: "", person: { ...person, account: "bo", newAccount: true, admin: true } }),
  );
  button("Test")?.click();
  await tick();
  const ok = document.querySelector('[role="status"]')?.textContent;
  expect(ok).toContain("The person can sign in.");
  expect(ok).toContain("A new MBL account is made: bo");
  expect(ok).toContain("Becomes an administrator.");
});

it("ties only accounts that are not tied, and unties after a question", async () => {
  const put = vi.spyOn(client, "PUT").mockResolvedValue({
    error: { error: { message: "validation: Nobody in the directory has that user name" } },
    response: new Response(null, { status: 422 }),
  } as never);
  const remove = vi.spyOn(client, "DELETE").mockResolvedValue(answer(undefined));
  const ask = vi.spyOn(window, "confirm").mockReturnValue(false);
  await show();
  const names = [...field("MBL account").querySelectorAll("option")].map((o) => o.textContent);
  expect(names).toEqual(["–", "admin"]);
  type("MBL account", "1", "change");
  type("User name in the directory", "root");
  button("Tie account")?.click();
  await tick();
  expect(put).toHaveBeenCalledWith("/api/v1/system/ldap/accounts/{id}", {
    params: { path: { id: 1 } },
    body: { directoryName: "root" },
  });
  expect(document.body.textContent).toContain("Nobody in the directory has that user name");

  button("Untie")?.click();
  await tick();
  expect(remove).not.toHaveBeenCalled();
  ask.mockReturnValue(true);
  button("Untie")?.click();
  await tick();
  expect(remove).toHaveBeenCalledWith("/api/v1/system/ldap/accounts/{id}", {
    params: { path: { id: 2 } },
  });
});
