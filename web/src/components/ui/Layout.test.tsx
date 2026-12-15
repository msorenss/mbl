import { render } from "solid-js/web";
import { afterEach, expect, it } from "vitest";
import { Field, Row, Stack } from "./Layout";

afterEach(() => {
  document.body.innerHTML = "";
});

it("stacks and rows use the spacing tokens", () => {
  const dispose = render(
    () => (
      <>
        <Stack gap={3}>a</Stack>
        <Row gap={2} wrap align="center" justify="flex-end">
          b
        </Row>
        <Row>c</Row>
      </>
    ),
    document.body,
  );
  const [stack, row, plain] = [...document.body.children] as HTMLElement[];
  expect(stack.style.flexDirection).toBe("column");
  expect(stack.style.gap).toBe("var(--space-3)");
  expect(row.style.display).toBe("flex");
  expect(row.style.gap).toBe("var(--space-2)");
  expect(row.style.flexWrap).toBe("wrap");
  expect(row.style.alignItems).toBe("center");
  expect(row.style.justifyContent).toBe("flex-end");
  expect(plain.style.flexWrap).toBe("");
  dispose();
});

it("a field labels its control and shows help only when given", () => {
  const dispose = render(
    () => (
      <>
        <Field for="name" label="Name" help="Shown to others">
          <input id="name" />
        </Field>
        <Field label="Plain" narrow>
          <input />
        </Field>
      </>
    ),
    document.body,
  );
  const label = document.querySelector('label[for="name"]');
  expect(label?.textContent).toBe("Name");
  expect(document.querySelectorAll(".mbl-help")).toHaveLength(1);
  expect(document.querySelectorAll(".mbl-field-narrow")).toHaveLength(1);
  dispose();
});
