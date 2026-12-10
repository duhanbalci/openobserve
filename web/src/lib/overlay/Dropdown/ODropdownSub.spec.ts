import { afterEach, describe, expect, it, vi } from "vitest";
import { h } from "vue";
import { flushPromises, mount } from "@vue/test-utils";
import { raw } from "@/types/i18n";
import ODropdown from "./ODropdown.vue";
import ODropdownSub from "./ODropdownSub.vue";
import ODropdownItem from "./ODropdownItem.vue";

let wrapper: ReturnType<typeof mount> | undefined;
afterEach(() => wrapper?.unmount());

describe("ODropdownSub", () => {
  it.each([
    ["ArrowRight", "ArrowLeft"],
    ["Enter", "Escape"],
  ])("supports %s/%s parent navigation and activates a nested action once", async (open, close) => {
    const select = vi.fn();
    wrapper = mount(ODropdown, {
      attachTo: document.body,
      props: { open: true },
      slots: {
        trigger: () => h("button", "Menu"),
        default: () => [
          h(
            ODropdownSub,
            { "data-test": "sub", textValue: raw("Export") },
            {
              trigger: () => "Export",
              default: () =>
                h(ODropdownItem, { "data-test": "csv", onSelect: select }, () => "CSV"),
            },
          ),
          h(ODropdownItem, { "data-test": "next" }, () => "Next"),
        ],
      },
    });
    await flushPromises();
    const item = (id: string) => document.querySelector<HTMLElement>(`[data-test="${id}"]`)!;
    const key = (key: string) =>
      document.activeElement!.dispatchEvent(
        new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }),
      );
    const sub = item("sub");
    sub.focus();
    key("ArrowDown");
    await vi.waitFor(() => expect(document.activeElement).toBe(item("next")));
    expect(item("csv")).toBeNull();
    sub.focus();
    key(open);
    await vi.waitFor(() => expect(document.activeElement).toBe(item("csv")));
    key(close);
    await vi.waitFor(() => expect(document.activeElement).toBe(sub));
    await vi.waitFor(() => expect(item("csv")).toBeNull());
    expect(sub.getAttribute("aria-expanded")).toBe("false");
    key("ArrowDown");
    await vi.waitFor(() => expect(document.activeElement).toBe(item("next")));
    expect(select).not.toHaveBeenCalled();
    sub.focus();
    key(open);
    await vi.waitFor(() => expect(document.activeElement).toBe(item("csv")));
    item("csv").click();
    await vi.waitFor(() => expect(select).toHaveBeenCalledTimes(1));
    await vi.waitFor(() => expect(item("sub")).toBeNull());
  });

  it("lines the submenu up with the trigger edge it is given", async () => {
    wrapper = mount(ODropdown, {
      attachTo: document.body,
      props: { open: true },
      slots: {
        trigger: () => h("button", "Menu"),
        default: () =>
          h(
            ODropdownSub,
            { "data-test": "sub", textValue: raw("Connectors"), align: "end" },
            {
              trigger: () => "Connectors",
              default: () => h(ODropdownItem, { "data-test": "inner" }, () => "Inner"),
            },
          ),
      },
    });
    await flushPromises();
    const sub = document.querySelector<HTMLElement>('[data-test="sub"]')!;
    sub.focus();
    sub.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    await vi.waitFor(() =>
      expect(
        document
          .querySelector('[data-test="inner"]')
          ?.closest("[data-align]")
          ?.getAttribute("data-align"),
      ).toBe("end"),
    );
  });

  it("stays open when the pointer comes back onto its own trigger", async () => {
    wrapper = mount(ODropdown, {
      attachTo: document.body,
      props: { open: true },
      slots: {
        trigger: () => h("button", "Menu"),
        default: () => [
          h(
            ODropdownSub,
            { "data-test": "sub", textValue: raw("Open as") },
            {
              trigger: () => h("span", { "data-test": "sub-label" }, "Open as"),
              default: () => h(ODropdownItem, { "data-test": "full" }, () => "Full page"),
            },
          ),
        ],
      },
    });
    await flushPromises();
    const item = (id: string) => document.querySelector<HTMLElement>(`[data-test="${id}"]`);
    const pointer = (target: Element, type: string) => {
      const event = new MouseEvent(type, { bubbles: type === "pointermove", cancelable: true });
      Object.defineProperty(event, "pointerType", { value: "mouse" });
      target.dispatchEvent(event);
    };
    const sub = item("sub")!;
    pointer(sub, "pointermove");
    await vi.waitFor(() => expect(item("full")).not.toBeNull());
    pointer(sub, "pointerleave");
    await flushPromises();
    pointer(item("sub-label")!, "pointermove");
    await flushPromises();
    expect(item("full")).not.toBeNull();
    expect(sub.getAttribute("aria-expanded")).toBe("true");
  });

  it("keeps a flipped submenu open on a slow diagonal across a sibling item", async () => {
    wrapper = mount(ODropdown, {
      attachTo: document.body,
      props: { open: true },
      slots: {
        trigger: () => h("button", "Menu"),
        default: () => [
          h(
            ODropdownSub,
            { "data-test": "sub", textValue: raw("Open as") },
            {
              trigger: () => "Open as",
              default: () => h(ODropdownItem, { "data-test": "full" }, () => "Full page"),
            },
          ),
          h(ODropdownItem, { "data-test": "delete" }, () => "Delete"),
        ],
      },
    });
    await flushPromises();
    const item = (id: string) => document.querySelector<HTMLElement>(`[data-test="${id}"]`);
    const pointer = (target: Element, type: string, x = 0, y = 0) => {
      const event = new MouseEvent(type, {
        bubbles: type === "pointermove",
        cancelable: true,
        clientX: x,
        clientY: y,
      });
      Object.defineProperty(event, "pointerType", { value: "mouse" });
      target.dispatchEvent(event);
      return event;
    };
    const sub = item("sub")!;
    pointer(sub, "pointermove", 760, 390);
    await vi.waitFor(() => expect(item("full")).not.toBeNull());
    const panel = item("full")!.closest<HTMLElement>("[role=menu]")!;
    vi.spyOn(panel, "getBoundingClientRect").mockReturnValue(
      DOMRect.fromRect({ x: 518, y: 373, width: 160, height: 106 }),
    );
    pointer(sub, "pointerleave", 707, 405);
    await new Promise((resolve) => setTimeout(resolve, 350));
    expect(pointer(item("delete")!, "pointermove", 697, 419).defaultPrevented).toBe(true);
    await flushPromises();
    expect(item("full")).not.toBeNull();
    expect(pointer(item("delete")!, "pointermove", 720, 425).defaultPrevented).toBe(false);
    await vi.waitFor(() => expect(item("full")).toBeNull());
  });

  it("keeps the submenu open when a real mouse steps straight down or 1px back mid-diagonal", async () => {
    wrapper = mount(ODropdown, {
      attachTo: document.body,
      props: { open: true },
      slots: {
        trigger: () => h("button", "Menu"),
        default: () => [
          h(
            ODropdownSub,
            { "data-test": "sub", textValue: raw("Saved Views") },
            {
              trigger: () => "Saved Views",
              default: () => h(ODropdownItem, { "data-test": "view" }, () => "View"),
            },
          ),
          h(ODropdownItem, { "data-test": "next" }, () => "Next"),
        ],
      },
    });
    await flushPromises();
    const item = (id: string) => document.querySelector<HTMLElement>(`[data-test="${id}"]`);
    const pointer = (target: Element, type: string, x = 0, y = 0) => {
      const event = new MouseEvent(type, {
        bubbles: type === "pointermove",
        cancelable: true,
        clientX: x,
        clientY: y,
      });
      Object.defineProperty(event, "pointerType", { value: "mouse" });
      target.dispatchEvent(event);
      return event;
    };
    const sub = item("sub")!;
    pointer(sub, "pointermove", 100, 20);
    await vi.waitFor(() => expect(item("view")).not.toBeNull());
    const panel = item("view")!.closest<HTMLElement>("[role=menu]")!;
    vi.spyOn(panel, "getBoundingClientRect").mockReturnValue(
      DOMRect.fromRect({ x: 240, y: 10, width: 320, height: 400 }),
    );
    pointer(sub, "pointerleave", 180, 40);
    await new Promise((resolve) => setTimeout(resolve, 350));
    expect(pointer(item("next")!, "pointermove", 180, 43).defaultPrevented).toBe(true);
    expect(pointer(item("next")!, "pointermove", 179, 45).defaultPrevented).toBe(true);
    expect(pointer(item("next")!, "pointermove", 185, 52).defaultPrevented).toBe(true);
    await flushPromises();
    expect(item("view")).not.toBeNull();
    expect(pointer(item("next")!, "pointermove", 150, 60).defaultPrevented).toBe(false);
    await vi.waitFor(() => expect(item("view")).toBeNull());
  });
  it.each([
    { side: "right", box: { x: 240, y: 10, width: 320, height: 400 }, step: -3 },
    { side: "left", box: { x: 0, y: 10, width: 100, height: 400 }, step: 3 },
  ])(
    "releases the safe area when the mouse creeps back slowly ($side submenu)",
    async ({ box, step }) => {
      wrapper = mount(ODropdown, {
        attachTo: document.body,
        props: { open: true },
        slots: {
          trigger: () => h("button", "Menu"),
          default: () => [
            h(
              ODropdownSub,
              { "data-test": "sub", textValue: raw("Saved Views") },
              {
                trigger: () => "Saved Views",
                default: () => h(ODropdownItem, { "data-test": "view" }, () => "View"),
              },
            ),
            h(ODropdownItem, { "data-test": "next" }, () => "Next"),
          ],
        },
      });
      await flushPromises();
      const item = (id: string) => document.querySelector<HTMLElement>(`[data-test="${id}"]`);
      const pointer = (target: Element, type: string, x = 0, y = 0) => {
        const event = new MouseEvent(type, {
          bubbles: type === "pointermove",
          cancelable: true,
          clientX: x,
          clientY: y,
        });
        Object.defineProperty(event, "pointerType", { value: "mouse" });
        target.dispatchEvent(event);
        return event;
      };
      const sub = item("sub")!;
      pointer(sub, "pointermove", 180, 40);
      await vi.waitFor(() => expect(item("view")).not.toBeNull());
      const panel = item("view")!.closest<HTMLElement>("[role=menu]")!;
      vi.spyOn(panel, "getBoundingClientRect").mockReturnValue(DOMRect.fromRect(box));
      pointer(sub, "pointerleave", 180, 40);
      await new Promise((resolve) => setTimeout(resolve, 350));
      const prevented = Array.from(
        { length: 10 },
        (_, i) => pointer(item("next")!, "pointermove", 180 + step * (i + 1), 40).defaultPrevented,
      );
      expect(prevented.indexOf(false)).toBeGreaterThan(-1);
      expect(prevented.indexOf(false)).toBeLessThan(5);
      await vi.waitFor(() => expect(item("view")).toBeNull());
    },
  );

  async function leaveTowardPanel(box: { x: number; y: number; width: number; height: number }) {
    wrapper = mount(ODropdown, {
      attachTo: document.body,
      props: { open: true },
      slots: {
        trigger: () => h("button", "Menu"),
        default: () => [
          h(
            ODropdownSub,
            { "data-test": "sub", textValue: raw("Saved Views") },
            {
              trigger: () => "Saved Views",
              default: () => h(ODropdownItem, { "data-test": "view" }, () => "View"),
            },
          ),
          h(ODropdownItem, { "data-test": "next" }, () => "Next"),
        ],
      },
    });
    await flushPromises();
    const item = (id: string) => document.querySelector<HTMLElement>(`[data-test="${id}"]`);
    const move = (x: number, y: number) => {
      const event = new MouseEvent("pointermove", {
        bubbles: true,
        cancelable: true,
        clientX: x,
        clientY: y,
      });
      Object.defineProperty(event, "pointerType", { value: "mouse" });
      item("next")!.dispatchEvent(event);
      return event.defaultPrevented;
    };
    const leave = new MouseEvent("pointerleave", { clientX: 150, clientY: 130 });
    Object.defineProperty(leave, "pointerType", { value: "mouse" });
    const sub = item("sub")!;
    const enter = new MouseEvent("pointermove", { bubbles: true, clientX: 150, clientY: 130 });
    Object.defineProperty(enter, "pointerType", { value: "mouse" });
    sub.dispatchEvent(enter);
    await vi.waitFor(() => expect(item("view")).not.toBeNull());
    const panel = item("view")!.closest<HTMLElement>("[role=menu]")!;
    vi.spyOn(panel, "getBoundingClientRect").mockReturnValue(DOMRect.fromRect(box));
    sub.dispatchEvent(leave);
    await new Promise((resolve) => setTimeout(resolve, 350));
    return { item, move };
  }

  it.each([
    { side: "right", box: { x: 300, y: 100, width: 200, height: 300 } },
    { side: "left", box: { x: 0, y: 100, width: 100, height: 300 } },
  ])(
    "releases the safe area when the mouse moves straight down ($side submenu)",
    async ({ box }) => {
      const { item, move } = await leaveTowardPanel(box);
      const prevented = Array.from({ length: 50 }, (_, i) => move(150, 130 + 2 * (i + 1)));
      expect(prevented.indexOf(false)).toBeGreaterThan(-1);
      expect(prevented.indexOf(false)).toBeLessThan(5);
      await vi.waitFor(() => expect(item("view")).toBeNull());
    },
  );

  it("keeps the submenu open on a diagonal with a few jitter steps until it reaches the panel", async () => {
    const { item, move } = await leaveTowardPanel({ x: 300, y: 100, width: 200, height: 300 });
    const path = [
      [160, 135],
      [160, 137],
      [159, 139],
      [175, 145],
      [190, 152],
      [190, 154],
      [210, 160],
      [240, 170],
      [239, 172],
      [239, 174],
      [270, 180],
      [295, 188],
    ];
    expect(path.map(([x, y]) => move(x, y))).toEqual(path.map(() => true));
    await flushPromises();
    expect(item("view")).not.toBeNull();
  });
});
