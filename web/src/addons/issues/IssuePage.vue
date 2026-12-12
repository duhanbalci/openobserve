<!-- This file is part of a fork of OpenObserve and is not part of the upstream project.
Licensed under the GNU Affero General Public License, version 3 or later. -->

<!--
  One issue. The left column answers "what happened": when it happens, one event
  at a time, and where in the code. The right column answers "to whom and where":
  the issue's facts and which services, routes and users its events come from.
-->
<template>
  <OPageLayout
    data-test="addon-issue"
    :title="raw(shortType)"
    :subtitle="raw(issue?.culprit ?? '')"
    icon="bug-report"
    :back="{ label: raw('Issues'), to: { name: 'addonIssues', query: { org_identifier: org } } }"
    scroll
    pad-y
  >
    <template v-if="issue" #title-trail>
      <div class="flex items-center gap-1">
        <OTag :variant="STATUS_VARIANTS[issue.status]" size="sm">
          {{ raw(STATUS_LABELS[issue.status]) }}
        </OTag>
        <OTag v-if="issue.regressed_at" variant="error-outline" size="sm">
          {{ raw("Regressed") }}
        </OTag>
      </div>
    </template>
    <template v-if="issue" #actions>
      <OButton variant="outline" size="sm" data-test="addon-issue-open-logs" @click="openLogs()">
        {{ raw("Open in Logs") }}
      </OButton>
      <OButton
        v-if="issue.status === 'unresolved'"
        variant="outline"
        size="sm"
        :disabled="saving"
        data-test="addon-issue-ignore"
        @click="setStatus('ignored')"
      >
        {{ raw("Ignore") }}
      </OButton>
      <OButton
        v-if="issue.status !== 'unresolved'"
        variant="outline"
        size="sm"
        :disabled="saving"
        data-test="addon-issue-reopen"
        @click="setStatus('unresolved')"
      >
        {{ raw("Reopen") }}
      </OButton>
      <OButton
        v-if="issue.status !== 'resolved'"
        variant="primary"
        size="sm"
        :disabled="saving"
        data-test="addon-issue-resolve"
        @click="setStatus('resolved')"
      >
        {{ raw("Resolve") }}
      </OButton>
    </template>

    <OEmptyState
      v-if="notFound"
      variant="no-results"
      :title="raw('This issue does not exist')"
      hide-action
      data-test="addon-issue-not-found"
    />

    <div v-else-if="issue" class="grid grid-cols-1 gap-4 xl:grid-cols-[minmax(0,1fr)_22rem]">
      <!-- What happened -->
      <div class="flex min-w-0 flex-col gap-4">
        <ErrorOccurrencesChart
          :buckets="buckets"
          :loading="loadingInsights"
          :current-timestamp="event?._timestamp"
        />

        <section :class="CARD" data-test="addon-issue-event">
          <div class="flex flex-wrap items-center gap-2">
            <OText variant="card-title" as="h3">
              {{ raw(total ? `Event ${index + 1} of ${total}` : "Event") }}
            </OText>
            <span
              v-if="event"
              class="text-text-secondary text-sm"
              data-test="addon-issue-event-time"
            >
              {{ absoluteTime(event._timestamp) }}
            </span>
            <span class="flex-1" />
            <OButton variant="outline" size="xs" :disabled="index === 0" @click="goTo(0)">
              {{ raw("Latest") }}
            </OButton>
            <OButton
              variant="outline"
              size="xs"
              :disabled="index === 0"
              data-test="addon-issue-newer"
              @click="goTo(index - 1)"
            >
              {{ raw("‹ Newer") }}
            </OButton>
            <OButton
              variant="outline"
              size="xs"
              :disabled="index >= total - 1"
              data-test="addon-issue-older"
              @click="goTo(index + 1)"
            >
              {{ raw("Older ›") }}
            </OButton>
            <OButton
              variant="outline"
              size="xs"
              :disabled="index >= total - 1"
              @click="goTo(total - 1)"
            >
              {{ raw("First") }}
            </OButton>
          </div>

          <OEmptyState
            v-if="!loadingEvent && !event"
            size="inline"
            variant="no-results"
            :title="
              raw(
                eventFailed ? 'The event could not be loaded' : 'No events in the stream any more',
              )
            "
            hide-action
            data-test="addon-issue-no-event"
          />

          <template v-if="event">
            <p
              class="text-base font-medium break-words whitespace-pre-wrap"
              data-test="addon-issue-message"
            >
              {{ message }}
            </p>

            <div class="flex flex-wrap gap-x-6 gap-y-2" data-test="addon-issue-highlights">
              <div v-for="[name, value] in highlights" :key="name" class="flex min-w-0 flex-col">
                <span class="text-text-secondary text-xs">{{ name }}</span>
                <span class="max-w-80 truncate text-sm" :title="value">{{ value }}</span>
              </div>
              <div v-if="event.session_id" class="flex items-end">
                <OButton
                  variant="outline"
                  size="xs"
                  data-test="addon-issue-open-session"
                  @click="openSession"
                >
                  {{ raw("Open session replay") }}
                </OButton>
              </div>
              <div v-if="event.trace_id" class="flex items-end">
                <OButton
                  variant="outline"
                  size="xs"
                  data-test="addon-issue-open-trace"
                  @click="openTrace"
                >
                  {{ raw("Open trace") }}
                </OButton>
              </div>
            </div>
          </template>
        </section>

        <section v-if="event && rawStack" :class="CARD" data-test="addon-issue-stack">
          <div class="flex items-center gap-2">
            <OText variant="card-title" as="h3">{{ raw("Stack trace") }}</OText>
            <OTag v-if="resolved" variant="success-soft" size="sm" data-test="addon-issue-mapped">
              {{ raw("Original source") }}
            </OTag>
            <span class="flex-1" />
            <OButton
              v-if="exceptions && !resolved && hiddenFrames"
              variant="outline"
              size="xs"
              data-test="addon-issue-all-frames"
              @click="allFrames = !allFrames"
            >
              {{ raw(allFrames ? "App frames only" : `All frames (+${hiddenFrames})`) }}
            </OButton>
            <OButton
              v-if="exceptions || resolved"
              variant="outline"
              size="xs"
              data-test="addon-issue-raw-stack"
              @click="rawView = !rawView"
            >
              {{ raw(rawView ? "Formatted" : "Raw") }}
            </OButton>
          </div>

          <OCodeBlock
            v-if="rawView || (!resolved && !exceptions)"
            :code="rawStack"
            :highlight="false"
          />
          <ol
            v-else-if="resolved"
            class="border-border-default overflow-hidden rounded border"
            data-test="addon-issue-resolved-stack"
          >
            <li
              v-for="(frame, position) in resolved"
              :key="position"
              class="border-border-default border-b last:border-b-0"
            >
              <div class="px-3 py-1.5">
                <div class="font-mono text-xs font-medium break-all">{{ frame.method }}</div>
                <div class="text-text-secondary font-mono text-xs break-all">
                  {{ frame.file }}:{{ frame.line }}:{{ frame.column }}
                </div>
              </div>
              <pre
                v-if="frame.context.length"
                class="bg-surface-subtle border-border-default overflow-x-auto border-t py-1 font-mono text-xs"
              ><div
                v-for="line in frame.context"
                :key="line.number"
                class="flex gap-3 px-3"
                :class="line.current ? 'bg-badge-error-soft-bg font-medium' : ''"
              ><span class="text-text-secondary w-10 shrink-0 text-right select-none">{{ line.number }}</span><span>{{ line.text }}</span></div></pre>
            </li>
          </ol>
          <template v-else>
            <div
              v-for="(exception, position) in exceptions"
              :key="position"
              class="border-border-default overflow-hidden rounded border"
            >
              <div class="bg-surface-subtle border-border-default border-b px-3 py-2">
                <div class="text-text-secondary text-xs">
                  {{ raw(position === 0 ? "Exception" : "Caused by") }}
                </div>
                <div class="font-mono text-sm font-medium break-all">{{ exception.type }}</div>
                <div class="text-sm break-words whitespace-pre-wrap">{{ exception.message }}</div>
              </div>
              <ol>
                <li
                  v-for="(row, rowIndex) in frameRows(exception.frames)"
                  :key="rowIndex"
                  class="border-border-default border-b px-3 py-1.5 last:border-b-0"
                >
                  <div v-if="row.kind === 'collapsed'" class="text-text-secondary text-xs">
                    {{ raw(`${row.count} library ${row.count === 1 ? "frame" : "frames"}`) }}
                  </div>
                  <template v-else>
                    <div
                      class="font-mono text-xs break-all"
                      :class="row.frame.inApp ? 'font-medium' : 'text-text-secondary'"
                    >
                      {{ row.frame.method }}
                    </div>
                    <div
                      v-if="row.frame.file"
                      class="text-text-secondary font-mono text-xs break-all"
                    >
                      {{ row.frame.file }}:{{ row.frame.line }}
                    </div>
                  </template>
                </li>
              </ol>
            </div>
          </template>
        </section>

        <section v-if="event" :class="CARD" data-test="addon-issue-fields">
          <div class="flex items-center gap-2">
            <OText variant="card-title" as="h3">{{ raw("All fields") }}</OText>
            <span class="flex-1" />
            <div class="w-64">
              <OSearchInput v-model="fieldFilter" :placeholder="raw('Filter fields')" />
            </div>
          </div>
          <dl class="grid grid-cols-[minmax(8rem,16rem)_1fr] gap-x-4 gap-y-1 text-sm">
            <template v-for="[name, value] in fields" :key="name">
              <dt class="text-text-secondary truncate font-mono text-xs" :title="name">
                {{ name }}
              </dt>
              <dd class="break-all">{{ value }}</dd>
            </template>
          </dl>
        </section>
      </div>

      <!-- To whom and where -->
      <aside class="flex min-w-0 flex-col gap-4">
        <section :class="CARD" data-test="addon-issue-facts">
          <dl class="grid grid-cols-[7rem_1fr] gap-x-3 gap-y-2 text-sm">
            <template v-for="fact in facts" :key="fact.label">
              <dt class="text-text-secondary">{{ raw(fact.label) }}</dt>
              <dd class="break-all">
                <template v-if="fact.time">
                  <OTimeCell :value="fact.time" unit="us" />
                  <div class="text-text-secondary text-xs">{{ absoluteTime(fact.time) }}</div>
                </template>
                <template v-else>{{ fact.value }}</template>
              </dd>
            </template>
          </dl>
        </section>

        <section
          v-for="facet in facets"
          :key="facet.field"
          :class="CARD"
          :data-test="`addon-issue-facet-${facet.field}`"
        >
          <OText variant="card-title" as="h3">{{ facet.field }}</OText>
          <button
            v-for="item in facet.values"
            :key="item.value"
            type="button"
            class="group flex w-full cursor-pointer flex-col gap-0.5 text-left"
            :title="raw(`Open the events with ${facet.field} = ${item.value} in Logs`)"
            @click="openLogs(facet.field, item.value)"
          >
            <span class="flex items-baseline gap-2 text-sm">
              <span class="min-w-0 flex-1 truncate group-hover:underline">{{ item.value }}</span>
              <span class="text-text-secondary text-xs">{{ share(item.count) }}</span>
            </span>
            <span class="bg-surface-subtle block h-1 w-full overflow-hidden rounded">
              <span class="bg-accent block h-full" :style="{ width: share(item.count) }" />
            </span>
          </button>
        </section>
      </aside>
    </div>
  </OPageLayout>
</template>

<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { useStore } from "vuex";
import { format } from "date-fns";

import ErrorOccurrencesChart from "@/components/rum/errorTracking/view/ErrorOccurrencesChart.vue";
import OTag from "@/lib/core/Badge/OTag.vue";
import OButton from "@/lib/core/Button/OButton.vue";
import OCodeBlock from "@/lib/core/Code/OCodeBlock.vue";
import OEmptyState from "@/lib/core/EmptyState/OEmptyState.vue";
import OPageLayout from "@/lib/core/PageLayout/OPageLayout.vue";
import OTimeCell from "@/lib/core/Table/cells/OTimeCell.vue";
import OText from "@/lib/core/Typography/OText.vue";
import { toast } from "@/lib/feedback/Toast/useToast";
import OSearchInput from "@/lib/forms/SearchInput/OSearchInput.vue";
import sourcemapsService from "@/services/sourcemaps";
import { raw } from "@/types/i18n";
import { b64EncodeUnicode } from "@/utils/zincutils";

import {
  countEvents,
  eventAt,
  occurrences,
  quoted,
  timeRange,
  topValues,
  type Bucket,
  type FacetValue,
  type LogEvent,
} from "./issueQueries";
import issuesService, { type Issue, type IssueStatus } from "./issuesService";
import { STATUS_LABELS, STATUS_VARIANTS } from "./issueStatus";
import { resolvedFrames, type ResolvedFrame, type TranslatedLine } from "./sourceMaps";
import { parseStackTrace, type StackFrame } from "./stackTrace";

type FrameRow = { kind: "frame"; frame: StackFrame } | { kind: "collapsed"; count: number };

const CARD =
  "rounded-default border-border-default bg-card-glass-bg flex flex-col gap-3 border p-3";
const SECOND = 1_000_000;
/** Shown under the message when the event has them, in this order. */
const HIGHLIGHT_FIELDS = [
  "service_name",
  "service",
  "version",
  "error_handling",
  "view_url_path",
  "browser_name",
  "os_name",
  "usr_id",
  "severity",
  "deployment_environment",
  "requestmethod",
  "requestpath",
  "actionname",
  "statuscode",
  "userid",
  "storeid",
  "machinename",
  "trace_id",
];
/** Fields whose spread across the events is worth a card, when the event has them. */
const FACET_FIELDS = [
  "service_name",
  "requestpath",
  "actionname",
  "userid",
  "storeid",
  "machinename",
  "version",
  "view_url_path",
  "browser_name",
  "os_name",
  "usr_id",
];
/** Shown in their own sections. */
const LONG_FIELDS = new Set(["body", "exception_stacktrace", "error", "error_stack"]);

const store = useStore();
const route = useRoute();
const router = useRouter();
const org = computed<string>(() => store.state.selectedOrganization?.identifier ?? "");
const id = computed(() => String(route.params.id ?? ""));

const issue = ref<Issue | null>(null);
const notFound = ref(false);
const saving = ref(false);

const total = ref(0);
const index = ref(0);
const event = ref<LogEvent | null>(null);
const loadingEvent = ref(false);
const eventFailed = ref(false);

const buckets = ref<Bucket[]>([]);
const facets = ref<{ field: string; values: FacetValue[] }[]>([]);
const loadingInsights = ref(false);

const allFrames = ref(false);
const rawView = ref(false);
const fieldFilter = ref("");

// An answer for an issue or an event the user has already left must not be shown.
let issueRequest = 0;
let eventRequest = 0;

const text = (value: unknown): string => (value == null ? "" : String(value));

const shortType = computed(() => {
  const title = issue.value?.title ?? "";
  // A dotted type name reads better by its last part; a message is kept whole.
  return /^[\w.`+]+$/.test(title) ? (title.split(".").pop() ?? title) : title;
});

const message = computed(() => {
  if (!event.value) return "";
  const { exception_message, error_message, body } = event.value;
  return text(exception_message) || text(error_message) || text(body).split("\n")[0];
});

// A backend event carries `exception_stacktrace`, a browser event `error_stack`.
const rawStack = computed(
  () => text(event.value?.exception_stacktrace) || text(event.value?.error_stack),
);
const exceptions = computed(() => (rawStack.value ? parseStackTrace(rawStack.value) : null));

// A browser event's stack points into minified bundles. When source maps were uploaded
// for its service, environment and version, the server translates it back.
const resolved = ref<ResolvedFrame[] | null>(null);
let resolveRequest = 0;

const resolveStack = async () => {
  const request = ++resolveRequest;
  resolved.value = null;
  const stack = text(event.value?.error_stack);
  if (!stack) return;
  try {
    const { data } = await sourcemapsService.translateStackTrace(org.value, {
      stacktrace: stack,
      service: text(event.value?.service) || undefined,
      version: text(event.value?.version) || undefined,
      env: text(event.value?.env) || undefined,
    });
    if (request !== resolveRequest) return;
    const answer = Array.isArray(data.stacktrace) ? data.stacktrace[0] : data.stacktrace;
    resolved.value = resolvedFrames((answer?.stack ?? []) as TranslatedLine[]);
  } catch {
    // Without a translation the page shows the stack as it was sent.
    if (request === resolveRequest) resolved.value = null;
  }
};

watch(event, resolveStack);
const hiddenFrames = computed(
  () =>
    exceptions.value?.flatMap((exception) => exception.frames).filter((frame) => !frame.inApp)
      .length ?? 0,
);

/** The frames to draw: every one, or the application's with each run of the rest folded. */
const frameRows = (frames: StackFrame[]): FrameRow[] => {
  const rows: FrameRow[] = [];
  for (const frame of frames) {
    if (allFrames.value || frame.inApp) {
      rows.push({ kind: "frame", frame });
      continue;
    }
    const last = rows[rows.length - 1];
    if (last?.kind === "collapsed") last.count += 1;
    else rows.push({ kind: "collapsed", count: 1 });
  }
  return rows;
};

const highlights = computed<[string, string][]>(() =>
  HIGHLIGHT_FIELDS.map((name): [string, string] => [name, text(event.value?.[name])]).filter(
    ([, value]) => value !== "",
  ),
);

const fields = computed<[string, string][]>(() => {
  const wanted = fieldFilter.value.trim().toLowerCase();
  return Object.entries(event.value ?? {})
    .filter(([name, value]) => !LONG_FIELDS.has(name) && text(value) !== "")
    .map(([name, value]): [string, string] => [name, text(value)])
    .filter(
      ([name, value]) =>
        !wanted || name.toLowerCase().includes(wanted) || value.toLowerCase().includes(wanted),
    )
    .sort(([a], [b]) => a.localeCompare(b));
});

const facts = computed<{ label: string; value?: string; time?: number }[]>(() => {
  const current = issue.value;
  if (!current) return [];
  return [
    { label: "Events", value: String(total.value || current.event_count) },
    { label: "Last seen", time: current.last_seen },
    { label: "First seen", time: current.first_seen },
    { label: "Stream", value: current.stream_name },
    { label: "Fingerprint", value: current.fingerprint },
    ...(current.regressed_at ? [{ label: "Regressed", time: current.regressed_at }] : []),
    ...(current.resolved_at ? [{ label: "Resolved", time: current.resolved_at }] : []),
    ...(current.resolved_by ? [{ label: "Resolved by", value: current.resolved_by }] : []),
  ];
});

const absoluteTime = (micros: number) =>
  format(new Date(Math.floor(micros / 1000)), "yyyy-MM-dd HH:mm:ss");

const share = (count: number) => (total.value ? `${Math.round((count / total.value) * 100)}%` : "");

const loadEvent = async () => {
  const current = issue.value;
  if (!current) return;
  const request = ++eventRequest;
  loadingEvent.value = true;
  try {
    const found = await eventAt(org.value, current, index.value);
    if (request !== eventRequest) return;
    event.value = found;
    eventFailed.value = false;
  } catch {
    if (request !== eventRequest) return;
    event.value = null;
    eventFailed.value = true;
  } finally {
    if (request === eventRequest) loadingEvent.value = false;
  }
};

const goTo = (next: number) => {
  index.value = Math.max(0, Math.min(next, Math.max(total.value - 1, 0)));
  void loadEvent();
};

const loadInsights = async (current: Issue, request: number) => {
  loadingInsights.value = true;
  try {
    const [count, histogram] = await Promise.all([
      countEvents(org.value, current),
      occurrences(org.value, current),
    ]);
    if (request !== issueRequest) return;
    total.value = count;
    buckets.value = histogram;
  } catch {
    if (request !== issueRequest) return;
    buckets.value = [];
  } finally {
    if (request === issueRequest) loadingInsights.value = false;
  }
};

/** A card per facet field the events carry and that has more to say than one value seen once. */
const loadFacets = async (current: Issue, request: number) => {
  const present = FACET_FIELDS.filter((field) => text(event.value?.[field]) !== "");
  const answers = await Promise.allSettled(
    present.map((field) => topValues(org.value, current, field)),
  );
  if (request !== issueRequest) return;
  facets.value = present
    .map((field, position) => {
      const answer = answers[position];
      return { field, values: answer.status === "fulfilled" ? answer.value : [] };
    })
    .filter((facet) => facet.values.length > 0);
};

const load = async () => {
  if (!org.value || !id.value) return;
  const request = ++issueRequest;
  issue.value = null;
  event.value = null;
  notFound.value = false;
  index.value = 0;
  total.value = 0;
  buckets.value = [];
  facets.value = [];
  try {
    const { data } = await issuesService.get(org.value, id.value);
    if (request !== issueRequest) return;
    issue.value = data;
  } catch {
    if (request !== issueRequest) return;
    notFound.value = true;
    return;
  }
  const current = issue.value;
  void loadInsights(current, request);
  await loadEvent();
  if (request === issueRequest) void loadFacets(current, request);
};

watch([org, id], load, { immediate: true });

const setStatus = async (status: IssueStatus) => {
  const current = issue.value;
  if (!current) return;
  saving.value = true;
  try {
    const { data } = await issuesService.setStatus(org.value, current.id, status);
    issue.value = data;
  } catch {
    toast({ variant: "error", message: raw("The issue could not be updated") });
  } finally {
    saving.value = false;
  }
};

const openLogs = (field?: string, value?: string) => {
  const current = issue.value;
  if (!current) return;
  const { start, end } = timeRange(current);
  const filter = [
    `error_fingerprint = ${quoted(current.fingerprint)}`,
    ...(field && value !== undefined ? [`${field} = ${quoted(value)}`] : []),
  ].join(" AND ");
  void router.push({
    name: "logs",
    query: {
      org_identifier: org.value,
      stream_type: "logs",
      stream: current.stream_name,
      from: String(start),
      to: String(end),
      sql_mode: "false",
      query: b64EncodeUnicode(filter) ?? "",
    },
  });
};

const openSession = () => {
  if (!event.value) return;
  const at = event.value._timestamp;
  void router.push({
    name: "SessionViewer",
    params: { id: text(event.value.session_id) },
    query: {
      start_time: String(at),
      end_time: String(at),
      event_time: String(Math.floor(at / 1000)),
      org_identifier: org.value,
    },
  });
};

const openTrace = () => {
  if (!event.value) return;
  void router.push({
    name: "traceDetails",
    query: {
      stream: "default",
      from: String(event.value._timestamp - 900 * SECOND),
      to: String(event.value._timestamp + 900 * SECOND),
      refresh: "0",
      org_identifier: org.value,
      trace_id: text(event.value.trace_id),
      reload: "true",
    },
  });
};
</script>
