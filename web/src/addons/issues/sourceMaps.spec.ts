// This file is part of a fork of OpenObserve and is not part of the upstream project.
// Licensed under the GNU Affero General Public License, version 3 or later.

import { describe, expect, it } from "vitest";

import { resolvedFrames, type TranslatedLine } from "./sourceMaps";

// Lines 4 to 11 of a file; the server counts the start from zero.
const SOURCE = [
  "}",
  "",
  "// Formats the price of a product for the list.",
  "export function formatPrice(product: Product): string {",
  "  const price = product.variant!.price;",
  '  return price.toFixed(2) + " TL";',
  "}",
  "",
].join("\n");

const translated = (line: string, stackLine = 8): TranslatedLine => ({
  line,
  source_info: {
    source: SOURCE,
    source_line_start: 3,
    source_line_end: 11,
    stack_line: stackLine,
    stack_col: 34,
  },
});

describe("resolvedFrames", () => {
  it("reads the function, file, line and column of a translated frame", () => {
    const [frame] = resolvedFrames([translated("at formatPrice @ ../../src/pricing.ts:8:34")])!;
    expect(frame.method).toBe("formatPrice");
    expect(frame.file).toBe("../../src/pricing.ts");
    expect(frame.line).toBe(8);
    expect(frame.column).toBe(34);
  });

  it("numbers the source lines and marks the one the frame points at", () => {
    const [frame] = resolvedFrames([translated("at formatPrice @ ../../src/pricing.ts:8:34")])!;
    expect(frame.context.find((line) => line.current)).toEqual({
      number: 8,
      text: "  const price = product.variant!.price;",
      current: true,
    });
    expect(frame.context.filter((line) => line.current)).toHaveLength(1);
  });

  it("keeps three lines before and after the frame's line", () => {
    const [frame] = resolvedFrames([translated("at formatPrice @ ../../src/pricing.ts:8:34")])!;
    expect(frame.context.map((line) => line.number)).toEqual([5, 6, 7, 8, 9, 10, 11]);
  });

  it("does not run past the start of the source text", () => {
    const [frame] = resolvedFrames([translated("at x @ ../../src/pricing.ts:5:1", 5)])!;
    expect(frame.context.map((line) => line.number)).toEqual([4, 5, 6, 7, 8]);
  });

  it("keeps a frame the server could not translate, without context", () => {
    const frames = resolvedFrames([
      translated("at formatPrice @ ../../src/pricing.ts:8:34"),
      { line: "at flushJobs @ https://app.example.com/assets/vendor-9aB2.js:2310:15" },
    ])!;
    expect(frames).toHaveLength(2);
    expect(frames[1]).toEqual({
      method: "flushJobs",
      file: "https://app.example.com/assets/vendor-9aB2.js",
      line: 2310,
      column: 15,
      context: [],
    });
  });

  it("shows a frame whose function the source map does not name as anonymous", () => {
    const [frame] = resolvedFrames([translated("at <unknown> @ ../../src/pricing.ts:8:34")])!;
    expect(frame.method).toBe("<anonymous>");
  });

  it("returns null when no frame was translated", () => {
    expect(resolvedFrames([])).toBeNull();
    expect(
      resolvedFrames([{ line: "at e @ https://app.example.com/assets/app.js:1:38" }]),
    ).toBeNull();
    expect(
      resolvedFrames([
        { line: "at e @ https://app.example.com/assets/app.js:1:38", source_info: null },
      ]),
    ).toBeNull();
  });
});
