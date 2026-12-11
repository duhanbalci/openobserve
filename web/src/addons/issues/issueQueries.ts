// This file is part of a fork of OpenObserve and is not part of the upstream project.
// Licensed under the GNU Affero General Public License, version 3 or later.

import searchService from "@/services/search";

import type { Issue } from "./issuesService";

export type LogEvent = Record<string, unknown> & { _timestamp: number };

export interface Bucket {
  ts: number;
  events: number;
}

export interface FacetValue {
  value: string;
  count: number;
}

const SECOND = 1_000_000;
const TARGET_BUCKETS = 40;
const INTERVALS: [label: string, micros: number][] = [
  ["1 minute", 60 * SECOND],
  ["5 minute", 300 * SECOND],
  ["15 minute", 900 * SECOND],
  ["1 hour", 3600 * SECOND],
  ["6 hour", 6 * 3600 * SECOND],
  ["1 day", 86400 * SECOND],
];

export const quoted = (value: string) => `'${value.replace(/'/g, "''")}'`;

/** The stream and the filter every query of an issue shares. */
const source = (issue: Issue) =>
  `FROM "${issue.stream_name.replace(/"/g, '""')}" WHERE error_fingerprint = ${quoted(issue.fingerprint)}`;

/** The whole life of the issue, with a margin so both ends are inside. */
export const timeRange = (issue: Issue) => ({
  start: issue.first_seen - SECOND,
  end: issue.last_seen + SECOND,
});

const run = async (org: string, issue: Issue, sql: string, from: number, size: number) => {
  const { start, end } = timeRange(issue);
  const { data } = await searchService.search(
    {
      org_identifier: org,
      query: { query: { sql, start_time: start, end_time: end, from, size } },
      page_type: "logs",
    },
    "ui",
  );
  return (data.hits ?? []) as Record<string, unknown>[];
};

export const countEvents = async (org: string, issue: Issue): Promise<number> => {
  const hits = await run(org, issue, `SELECT count(*) AS events ${source(issue)}`, 0, 1);
  return Number(hits[0]?.events ?? 0);
};

/** The event at `index`, counted from the latest one. */
export const eventAt = async (org: string, issue: Issue, index: number) => {
  const sql = `SELECT * ${source(issue)} ORDER BY _timestamp DESC`;
  const hits = await run(org, issue, sql, index, 1);
  return (hits[0] as LogEvent | undefined) ?? null;
};

/** Events per time bucket over the issue's life, empty buckets included. */
export const occurrences = async (org: string, issue: Issue): Promise<Bucket[]> => {
  const { start, end } = timeRange(issue);
  const [interval, step] =
    INTERVALS.find(([, micros]) => (end - start) / micros <= TARGET_BUCKETS) ??
    INTERVALS[INTERVALS.length - 1];
  const sql = `SELECT histogram(_timestamp, '${interval}') AS ts, count(*) AS events ${source(issue)} GROUP BY ts ORDER BY ts`;
  const hits = await run(org, issue, sql, 0, 1000);
  const counted = new Map<number, number>();
  for (const hit of hits) {
    // The bucket start comes back as a UTC date-time without its zone.
    counted.set(Date.parse(`${hit.ts}Z`) * 1000, Number(hit.events ?? 0));
  }
  const buckets: Bucket[] = [];
  for (let ts = Math.floor(start / step) * step; ts <= end; ts += step) {
    buckets.push({ ts, events: counted.get(ts) ?? 0 });
  }
  return buckets;
};

/** The most frequent values of one field among the issue's events. */
export const topValues = async (org: string, issue: Issue, field: string, limit = 5) => {
  const sql = `SELECT ${field} AS value, count(*) AS events ${source(issue)} AND ${field} IS NOT NULL GROUP BY value ORDER BY events DESC`;
  const hits = await run(org, issue, sql, 0, limit);
  return hits.map((hit): FacetValue => ({
    value: String(hit.value ?? ""),
    count: Number(hit.events ?? 0),
  }));
};
