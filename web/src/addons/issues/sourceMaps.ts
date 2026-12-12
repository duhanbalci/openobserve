// This file is part of a fork of OpenObserve and is not part of the upstream project.
// Licensed under the GNU Affero General Public License, version 3 or later.

/** One line of the original source around a frame. */
export interface SourceLine {
  number: number;
  text: string;
  /** The line the frame points at. */
  current: boolean;
}

/** A stack frame translated back to the original source. */
export interface ResolvedFrame {
  method: string;
  file: string;
  line: number;
  column: number;
  /** The lines around the frame; empty when the source map carries no source text. */
  context: SourceLine[];
}

/** One line of the answer of `POST /api/{org}/sourcemaps/stacktrace`. */
export interface TranslatedLine {
  line?: string;
  source_info?: {
    source: string;
    source_line_start: number;
    source_line_end: number;
    stack_line: number;
    stack_col: number;
  } | null;
}

/** Lines shown before and after the line a frame points at. */
export const CONTEXT_LINES = 3;

/**
 * The frames the server could translate. Returns `null` when it translated none,
 * which means no source map matches the event's service, environment and version.
 */
export const resolvedFrames = (lines: TranslatedLine[]): ResolvedFrame[] | null => {
  if (!lines.some((line) => line.source_info)) return null;
  return lines.flatMap((line): ResolvedFrame[] => {
    const parts = FRAME.exec(line.line ?? "");
    if (!parts?.groups) return [];
    const { method, file } = parts.groups;
    return [
      {
        method: method === "<unknown>" ? "<anonymous>" : method,
        file,
        line: Number(parts.groups.line),
        column: Number(parts.groups.column),
        context: context(line.source_info),
      },
    ];
  });
};

// `at fn @ file:line:col`, the shape the server writes a frame in.
const FRAME = /^\s*at (?<method>.+?) @ (?<file>.+):(?<line>\d+):(?<column>\d+)\s*$/;

const context = (info: TranslatedLine["source_info"]): SourceLine[] => {
  if (!info) return [];
  // The server counts the first line of `source` from zero, and the frame's line from one.
  const first = info.source_line_start + 1;
  return info.source
    .split("\n")
    .map((text, offset) => ({
      number: first + offset,
      text,
      current: first + offset === info.stack_line,
    }))
    .filter((line) => Math.abs(line.number - info.stack_line) <= CONTEXT_LINES);
};
