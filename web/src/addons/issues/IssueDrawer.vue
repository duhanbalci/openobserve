<!-- This file is part of a fork of OpenObserve and is not part of the upstream project.
Licensed under the GNU Affero General Public License, version 3 or later. -->

<!--
  One issue: what it is, how often and when it happened, and its latest events
  with the stack trace. The events are read from the stream, so they are exact
  even where the issue's own event count is not.
-->
<template>
  <ODrawer
    :open="!!issue"
    size="xl"
    :title="raw(issue?.title ?? '')"
    :sub-title="raw(issue?.culprit ?? '')"
    data-test="addon-issue-drawer"
    @update:open="(open: boolean) => !open && emit('close')"
  >
    <div v-if="issue" class="flex flex-col gap-4 p-4">
      <div class="flex flex-wrap items-center gap-2">
        <OTag :variant="STATUS_VARIANTS[issue.status]" size="sm">
          {{ raw(STATUS_LABELS[issue.status]) }}
        </OTag>
        <OTag v-if="issue.regressed_at" variant="error-outline" size="sm">
          {{ raw("Regressed") }}
        </OTag>
        <span class="flex-1" />
        <OButton variant="outline" size="sm" data-test="addon-issue-open-logs" @click="openLogs">
          {{ raw("Open in Logs") }}
        </OButton>
        <OButton
          v-if="issue.status !== 'resolved'"
          variant="primary"
          size="sm"
          data-test="addon-issue-resolve"
          @click="emit('set-status', issue, 'resolved')"
        >
          {{ raw("Resolve") }}
        </OButton>
        <OButton
          v-if="issue.status === 'unresolved'"
          variant="outline"
          size="sm"
          data-test="addon-issue-ignore"
          @click="emit('set-status', issue, 'ignored')"
        >
          {{ raw("Ignore") }}
        </OButton>
        <OButton
          v-if="issue.status !== 'unresolved'"
          variant="outline"
          size="sm"
          data-test="addon-issue-reopen"
          @click="emit('set-status', issue, 'unresolved')"
        >
          {{ raw("Reopen") }}
        </OButton>
      </div>

      <dl class="grid grid-cols-2 gap-x-6 gap-y-2 text-sm md:grid-cols-4">
        <div v-for="fact in facts" :key="fact.label">
          <dt class="text-text-secondary">{{ raw(fact.label) }}</dt>
          <dd class="break-all">
            <OTimeCell v-if="fact.time" :value="fact.time" unit="us" />
            <template v-else>{{ fact.value }}</template>
          </dd>
        </div>
      </dl>

      <OEmptyState
        v-if="!loading && !events.length"
        size="inline"
        variant="no-results"
        :title="raw(failed ? 'The events could not be loaded' : 'No events in the stream any more')"
        hide-action
        data-test="addon-issue-no-events"
      />

      <template v-if="selected">
        <section class="flex flex-col gap-2">
          <OText variant="card-title" as="h3">{{ raw("Events") }}</OText>
          <div class="flex flex-wrap gap-1">
            <OButton
              v-for="(event, index) in events"
              :key="index"
              :variant="index === selectedIndex ? 'primary' : 'outline'"
              size="xs"
              :data-test="`addon-issue-event-${index}`"
              @click="selectedIndex = index"
            >
              <OTimeCell :value="event._timestamp" unit="us" />
            </OButton>
          </div>
        </section>

        <section class="flex flex-col gap-2">
          <OText variant="card-title" as="h3">{{ raw("Message") }}</OText>
          <p class="text-sm break-words whitespace-pre-wrap" data-test="addon-issue-message">
            {{ message }}
          </p>
          <div v-if="selected.trace_id">
            <OButton
              variant="ghost-primary"
              size="sm"
              data-test="addon-issue-open-trace"
              @click="openTrace"
            >
              {{ raw("Open trace") }}
            </OButton>
          </div>
        </section>

        <section v-if="stackTrace" class="flex flex-col gap-2">
          <OText variant="card-title" as="h3">{{ raw("Stack trace") }}</OText>
          <OCodeBlock :code="stackTrace" :highlight="false" data-test="addon-issue-stack" />
        </section>

        <section class="flex flex-col gap-2">
          <OText variant="card-title" as="h3">{{ raw("Fields") }}</OText>
          <dl class="grid grid-cols-[minmax(8rem,14rem)_1fr] gap-x-4 gap-y-1 text-sm">
            <template v-for="[name, value] in fields" :key="name">
              <dt class="text-text-secondary truncate" :title="name">{{ name }}</dt>
              <dd class="break-all">{{ value }}</dd>
            </template>
          </dl>
        </section>
      </template>
    </div>
  </ODrawer>
</template>

<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useRouter } from "vue-router";
import { useStore } from "vuex";

import OTag from "@/lib/core/Badge/OTag.vue";
import OButton from "@/lib/core/Button/OButton.vue";
import OCodeBlock from "@/lib/core/Code/OCodeBlock.vue";
import OEmptyState from "@/lib/core/EmptyState/OEmptyState.vue";
import OTimeCell from "@/lib/core/Table/cells/OTimeCell.vue";
import OText from "@/lib/core/Typography/OText.vue";
import ODrawer from "@/lib/overlay/Drawer/ODrawer.vue";
import searchService from "@/services/search";
import { raw } from "@/types/i18n";
import { b64EncodeUnicode } from "@/utils/zincutils";

import type { Issue, IssueStatus } from "./issuesService";
import { STATUS_LABELS, STATUS_VARIANTS } from "./issueStatus";

type LogEvent = Record<string, unknown> & { _timestamp: number };

const MAX_EVENTS = 10;
/** Shown in their own sections, or internal. */
const HIDDEN_FIELDS = new Set(["body", "exception_stacktrace", "error", "_timestamp"]);
const SECOND = 1_000_000;

const props = defineProps<{ issue: Issue | null }>();
const emit = defineEmits<{
  close: [];
  "set-status": [issue: Issue, status: IssueStatus];
}>();

const store = useStore();
const router = useRouter();
const org = computed<string>(() => store.state.selectedOrganization?.identifier ?? "");

const events = ref<LogEvent[]>([]);
const selectedIndex = ref(0);
const loading = ref(false);
const failed = ref(false);
// An answer for an issue the user has already closed must not show under the next one.
let request = 0;

const selected = computed<LogEvent | undefined>(() => events.value[selectedIndex.value]);

const text = (value: unknown): string => (value == null ? "" : String(value));

const message = computed(() => {
  const event = selected.value;
  if (!event) return "";
  return text(event.exception_message) || text(event.body).split("\n")[0];
});

const stackTrace = computed(() => text(selected.value?.exception_stacktrace));

const fields = computed<[string, string][]>(() =>
  Object.entries(selected.value ?? {})
    .filter(([name, value]) => !HIDDEN_FIELDS.has(name) && text(value) !== "")
    .map(([name, value]): [string, string] => [name, text(value)])
    .sort(([a], [b]) => a.localeCompare(b)),
);

const facts = computed(() => {
  const issue = props.issue;
  if (!issue) return [];
  return [
    { label: "Events", value: String(issue.event_count) },
    { label: "First seen", time: issue.first_seen },
    { label: "Last seen", time: issue.last_seen },
    { label: "Stream", value: issue.stream_name },
    { label: "Fingerprint", value: issue.fingerprint },
    ...(issue.resolved_by ? [{ label: "Resolved by", value: issue.resolved_by }] : []),
    ...(issue.resolved_at ? [{ label: "Resolved", time: issue.resolved_at }] : []),
    ...(issue.regressed_at ? [{ label: "Regressed", time: issue.regressed_at }] : []),
  ];
});

const quoted = (value: string) => `'${value.replace(/'/g, "''")}'`;

const loadEvents = async (issue: Issue | null) => {
  const current = ++request;
  events.value = [];
  selectedIndex.value = 0;
  failed.value = false;
  if (!issue) return;
  loading.value = true;
  try {
    const stream = issue.stream_name.replace(/"/g, '""');
    const { data } = await searchService.search(
      {
        org_identifier: org.value,
        query: {
          query: {
            sql: `SELECT * FROM "${stream}" WHERE error_fingerprint = ${quoted(issue.fingerprint)} ORDER BY _timestamp DESC`,
            start_time: issue.first_seen - SECOND,
            end_time: issue.last_seen + SECOND,
            from: 0,
            size: MAX_EVENTS,
          },
        },
        page_type: "logs",
      },
      "ui",
    );
    if (current !== request) return;
    events.value = data.hits ?? [];
  } catch {
    if (current !== request) return;
    failed.value = true;
  } finally {
    if (current === request) loading.value = false;
  }
};

watch(
  () => props.issue?.id,
  () => loadEvents(props.issue),
  { immediate: true },
);

const openLogs = () => {
  const issue = props.issue;
  if (!issue) return;
  void router.push({
    name: "logs",
    query: {
      org_identifier: org.value,
      stream_type: "logs",
      stream: issue.stream_name,
      from: String(issue.first_seen - SECOND),
      to: String(issue.last_seen + SECOND),
      sql_mode: "false",
      query: b64EncodeUnicode(`error_fingerprint = ${quoted(issue.fingerprint)}`) ?? "",
    },
  });
};

const openTrace = () => {
  const event = selected.value;
  if (!event) return;
  void router.push({
    name: "traceDetails",
    query: {
      stream: "default",
      from: String(event._timestamp - 900 * SECOND),
      to: String(event._timestamp + 900 * SECOND),
      refresh: "0",
      org_identifier: org.value,
      trace_id: text(event.trace_id),
      reload: "true",
    },
  });
};
</script>
