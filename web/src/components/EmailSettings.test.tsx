import { createComponent, render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import EmailSettings from "./EmailSettings";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.replaceChildren();
  vi.restoreAllMocks();
});
const ok = (data: unknown) => ({ data, response: new Response() }) as never;
const empty = {
  configured: false,
  host: "",
  port: 587,
  security: "starttls",
  username: "",
  hasPassword: false,
  from: "",
  fromName: "",
  linkBase: "",
};
const show = () => {
  dispose = render(() => createComponent(EmailSettings, {}), document.body);
};
const field = (label: string) =>
  [...document.querySelectorAll("label")]
    .find((l) => l.textContent?.trim().startsWith(label))
    ?.querySelector<HTMLInputElement>("input,select");
const type = (label: string, value: string, event = "input") => {
  const input = field(label);
  if (!input) throw new Error(`no field ${label}`);
  input.value = value;
  input.dispatchEvent(new Event(event, { bubbles: true }));
};
const press = (label: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === label)?.click();

it("needs only an address and an app password for a known service", async () => {
  vi.spyOn(client, "GET").mockResolvedValue(ok(empty));
  const put = vi.spyOn(client, "PUT").mockResolvedValue(ok({ ...empty, configured: true }));
  show();
  await Promise.resolve();
  expect(field("SMTP server")).toBeUndefined();
  type("Email address", "kim@gmail.com");
  type("App password", "abcd efgh ijkl mnop");
  type("MBL's address in the emails", "https://mbl.example.com");
  press("Save");
  await vi.waitFor(() => expect(put).toHaveBeenCalled());
  expect(put.mock.calls[0]?.[1]).toEqual({
    body: {
      host: "smtp.gmail.com",
      port: 587,
      security: "starttls",
      username: "kim@gmail.com",
      password: "abcdefghijklmnop",
      from: "kim@gmail.com",
      fromName: "",
      linkBase: "https://mbl.example.com",
    },
  });
});

it("keeps every field of another mail server", async () => {
  vi.spyOn(client, "GET").mockResolvedValue(
    ok({
      ...empty,
      configured: true,
      host: "mail.example.com",
      port: 2525,
      username: "relay",
      from: "mbl@example.com",
      hasPassword: true,
      linkBase: "https://mbl.example.com",
    }),
  );
  const put = vi.spyOn(client, "PUT").mockResolvedValue(ok(empty));
  show();
  await vi.waitFor(() => expect(field("SMTP server")?.value).toBe("mail.example.com"));
  expect(field("Send a test message to")?.value).toBe("mbl@example.com");
  expect(field("Password")?.placeholder).toContain("Saved");
  type("Email service", "gmail", "change");
  // That password is for the other server.
  expect(field("App password")?.placeholder).toBe("");
  type("Email service", "other", "change");
  press("Save");
  await vi.waitFor(() => expect(put).toHaveBeenCalled());
  expect(put.mock.calls[0]?.[1]).toMatchObject({
    body: { host: "mail.example.com", port: 2525, username: "relay", password: undefined },
  });
});

it("shows what to do when the mail server says no", async () => {
  vi.spyOn(client, "GET").mockResolvedValue(
    ok({ ...empty, configured: true, host: "smtp.gmail.com", username: "a@b.se", from: "a@b.se" }),
  );
  vi.spyOn(client, "POST").mockResolvedValue({
    error: {
      error: { message: "external service: No connection to x:1. Check the server name." },
    },
    response: new Response(null, { status: 503 }),
  } as never);
  show();
  await vi.waitFor(() => expect(field("Send a test message to")?.value).toBe("a@b.se"));
  expect(field("App password")).toBeTruthy();
  press("Send test");
  await vi.waitFor(() =>
    expect(document.querySelector('[role="alert"]')?.textContent).toBe(
      "No connection to x:1. Check the server name.",
    ),
  );
});
