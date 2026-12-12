// This file is part of a fork of OpenObserve and is not part of the upstream project.
// Licensed under the GNU Affero General Public License, version 3 or later.

/** One `at ...` line of a stack trace. */
export interface StackFrame {
  method: string;
  file: string | null;
  line: number | null;
  /** The frame is the application's own code, not a framework's or a library's. */
  inApp: boolean;
}

/** One exception of the chain: the logged one first, then each inner exception. */
export interface StackException {
  type: string;
  message: string;
  frames: StackFrame[];
}

const TYPE = "[^\\s:]+";
const HEADER = new RegExp(`^(${TYPE})(?:: ([\\s\\S]*))?$`);
const INNER = new RegExp(`^\\s*---> (${TYPE})(?:: ([\\s\\S]*))?$`);
const END_OF_INNER = /^\s*--- End of inner exception stack trace ---\s*$/;
// JavaScript: `at fn @ file:line:col` as the RUM SDK writes it, then V8's `at fn (file:line:col)`
// and `at file:line:col`.
const SCRIPT_FRAMES = [
  /^\s+at (?<method>.+?) @ (?<file>.+):(?<line>\d+):\d+\s*$/,
  /^\s+at (?<method>.+?) \((?<file>.+):(?<line>\d+):\d+\)\s*$/,
  /^\s+at (?<file>[^\s()]+):(?<line>\d+):\d+\s*$/,
];
// `at Namespace.Type.Method(args)`, with ` in file:line N` when the symbols are there.
// A JavaScript frame has a space before its bracket and so does not match.
const FRAME = /^\s+at (\S[^(]*[^\s(]\(.*?\))(?: in (.+):line (\d+))?\s*$/;

/**
 * Reads a .NET or a JavaScript stack trace. Returns `null` for text in any other
 * shape, which the page then shows as it is.
 */
export const parseStackTrace = (raw: string): StackException[] | null => {
  const lines = raw.split(/\r?\n/);
  const first = HEADER.exec(lines[0] ?? "");
  if (!first) return null;

  const exceptions: StackException[] = [{ type: first[1], message: first[2] ?? "", frames: [] }];
  // The exceptions still waiting for their frames; the innermost one is written first.
  const open: StackException[] = [exceptions[0]];
  let latest = exceptions[0];

  for (const line of lines.slice(1)) {
    const script = SCRIPT_FRAMES.map((pattern) => pattern.exec(line)).find(Boolean);
    if (script?.groups) {
      open[open.length - 1]?.frames.push({
        method: script.groups.method ?? "<anonymous>",
        file: script.groups.file,
        line: Number(script.groups.line),
        inApp: false,
      });
      continue;
    }
    const frame = FRAME.exec(line);
    if (frame) {
      open[open.length - 1]?.frames.push({
        method: frame[1],
        file: frame[2] ?? null,
        line: frame[3] ? Number(frame[3]) : null,
        inApp: false,
      });
      continue;
    }
    const inner = INNER.exec(line);
    if (inner) {
      latest = { type: inner[1], message: inner[2] ?? "", frames: [] };
      exceptions.push(latest);
      open.push(latest);
      continue;
    }
    if (END_OF_INNER.test(line)) {
      open.pop();
      continue;
    }
    // Anything else before an exception's first frame is the rest of its message.
    if (!latest.frames.length && line.trim()) latest.message += `\n${line}`;
  }

  const frames = exceptions.flatMap((exception) => exception.frames);
  if (!frames.length) return null;
  // Only code built with its symbols names a file. Without any, nothing tells the two apart.
  const someNameAFile = frames.some((frame) => frame.file !== null);
  for (const frame of frames) frame.inApp = !someNameAFile || frame.file !== null;
  return exceptions;
};
