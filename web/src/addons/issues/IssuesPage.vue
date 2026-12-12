<!-- This file is part of a fork of OpenObserve and is not part of the upstream project.
Licensed under the GNU Affero General Public License, version 3 or later. -->

<!--
  Error issues: one row per error fingerprint, with the workflow a log search
  does not have: resolve, ignore, and a mark when a resolved error comes back.
-->
<template>
  <OPageLayout
    data-test="addon-issues"
    :title="raw('Issues')"
    icon="bug-report"
    :subtitle="
      raw('Errors grouped by fingerprint. A resolved issue reopens when it is seen again.')
    "
    tabs-below
  >
    <template #header-tabs>
      <OTabs
        :model-value="tab"
        align="left"
        class="flex-1"
        data-test="addon-issues-tabs"
        @update:model-value="(next) => (tab = next as Tab)"
      >
        <OTab
          v-for="name in TABS"
          :key="name"
          :name="name"
          :label="raw(TAB_LABELS[name])"
          :data-test="`addon-issues-tab-${name}`"
        />
      </OTabs>
    </template>
    <template #actions>
      <OButton
        v-for="name in SOURCES"
        :key="name"
        :variant="source === name ? 'primary' : 'outline'"
        size="sm"
        :data-test="`addon-issues-source-${name}`"
        @click="source = name"
      >
        {{ raw(SOURCE_LABELS[name]) }}
      </OButton>
      <OButton
        variant="outline"
        size="sm"
        data-test="addon-issues-notifications"
        @click="notificationsOpen = true"
      >
        {{ raw("Notifications") }}
      </OButton>
      <OButton variant="outline" size="sm" data-test="addon-issues-refresh" @click="load">
        {{ raw("Refresh") }}
      </OButton>
    </template>

    <OEmptyState
      v-if="!loading && !shown.length"
      variant="no-results"
      :title="raw(failed ? 'Issues could not be loaded' : emptyTitle)"
      hide-action
      data-test="addon-issues-empty"
    />
    <OTable
      v-else
      :data="shown"
      :columns="columns"
      row-key="id"
      :loading="loading"
      pagination="client"
      table-id="addon-issues"
      data-test="addon-issues-table"
      @row-click="open"
    >
      <template #cell-title="{ row }">
        <div class="flex min-w-0 flex-col py-1">
          <span class="truncate font-medium" :title="row.title">{{ row.title }}</span>
          <span
            v-if="row.culprit"
            class="text-text-secondary truncate text-sm"
            :title="row.culprit"
          >
            {{ row.culprit }}
          </span>
        </div>
      </template>

      <template #cell-status="{ row }">
        <div class="flex items-center gap-1">
          <OTag :variant="STATUS_VARIANTS[row.status as IssueStatus]" size="sm">
            {{ raw(STATUS_LABELS[row.status as IssueStatus]) }}
          </OTag>
          <OTag v-if="row.regressed_at" variant="error-outline" size="sm">
            {{ raw("Regressed") }}
          </OTag>
        </div>
      </template>

      <template #cell-stream_name="{ row }">
        <div class="flex min-w-0 flex-col py-1">
          <span>{{ raw(SOURCE_LABELS[sourceOf(row as Issue)]) }}</span>
          <span class="text-text-secondary truncate text-sm">{{ row.stream_name }}</span>
        </div>
      </template>

      <template #cell-first_seen="{ row }">
        <OTimeCell :value="row.first_seen" unit="us" />
      </template>

      <template #cell-last_seen="{ row }">
        <OTimeCell :value="row.last_seen" unit="us" />
      </template>

      <template #cell-actions="{ row }">
        <div class="flex justify-end gap-1">
          <OButton
            v-if="row.status !== 'resolved'"
            variant="ghost-success"
            size="sm"
            :disabled="saving === row.id"
            :data-test="`addon-issues-resolve-${row.id}`"
            @click.stop="setStatus(row, 'resolved')"
          >
            {{ raw("Resolve") }}
          </OButton>
          <OButton
            v-if="row.status === 'unresolved'"
            variant="ghost-muted"
            size="sm"
            :disabled="saving === row.id"
            :data-test="`addon-issues-ignore-${row.id}`"
            @click.stop="setStatus(row, 'ignored')"
          >
            {{ raw("Ignore") }}
          </OButton>
          <OButton
            v-if="row.status !== 'unresolved'"
            variant="ghost"
            size="sm"
            :disabled="saving === row.id"
            :data-test="`addon-issues-reopen-${row.id}`"
            @click.stop="setStatus(row, 'unresolved')"
          >
            {{ raw("Reopen") }}
          </OButton>
        </div>
      </template>
    </OTable>
    <IssueNotificationsDialog v-if="notificationsOpen" v-model:open="notificationsOpen" />
  </OPageLayout>
</template>

<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { useRouter } from "vue-router";
import { useStore } from "vuex";

import OTag from "@/lib/core/Badge/OTag.vue";
import OButton from "@/lib/core/Button/OButton.vue";
import OEmptyState from "@/lib/core/EmptyState/OEmptyState.vue";
import OPageLayout from "@/lib/core/PageLayout/OPageLayout.vue";
import OTable from "@/lib/core/Table/OTable.vue";
import type { OTableColumnDef } from "@/lib/core/Table/OTable.types";
import OTimeCell from "@/lib/core/Table/cells/OTimeCell.vue";
import { toast } from "@/lib/feedback/Toast/useToast";
import OTab from "@/lib/navigation/Tabs/OTab.vue";
import OTabs from "@/lib/navigation/Tabs/OTabs.vue";
import { raw } from "@/types/i18n";

import IssueNotificationsDialog from "./IssueNotificationsDialog.vue";
import issuesService, { type Issue, type IssueStatus } from "./issuesService";
import { STATUS_LABELS, STATUS_VARIANTS } from "./issueStatus";

type Tab = IssueStatus | "all";
type Source = "all" | "backend" | "browser";

const SOURCES: readonly Source[] = ["all", "backend", "browser"];
const SOURCE_LABELS: Record<Source, string> = {
  all: "All sources",
  backend: "Backend",
  browser: "Browser",
};
/** The stream every RUM event is written to. */
const RUM_STREAM = "_rumdata";

const sourceOf = (issue: Issue): Source =>
  issue.stream_name === RUM_STREAM ? "browser" : "backend";

const TABS: readonly Tab[] = ["unresolved", "resolved", "ignored", "all"];
const TAB_LABELS: Record<Tab, string> = {
  unresolved: "Unresolved",
  resolved: "Resolved",
  ignored: "Ignored",
  all: "All",
};
const EMPTY_TITLES: Record<Tab, string> = {
  unresolved: "No unresolved issues",
  resolved: "No resolved issues",
  ignored: "No ignored issues",
  all: "No issues yet",
};

const store = useStore();
const notificationsOpen = ref(false);
const router = useRouter();
const org = computed<string>(() => store.state.selectedOrganization?.identifier ?? "");

const tab = ref<Tab>("unresolved");
const source = ref<Source>("all");
const issues = ref<Issue[]>([]);
const loading = ref(false);
const failed = ref(false);
const saving = ref<string | null>(null);

const shown = computed(() =>
  source.value === "all"
    ? issues.value
    : issues.value.filter((issue) => sourceOf(issue) === source.value),
);
const emptyTitle = computed(() =>
  source.value !== "all" && issues.value.length
    ? `No ${SOURCE_LABELS[source.value].toLowerCase()} issues here`
    : EMPTY_TITLES[tab.value],
);
// A slow answer for a tab the user has already left must not replace the current list.
let request = 0;

const load = async () => {
  if (!org.value) return;
  const current = ++request;
  loading.value = true;
  try {
    const status = tab.value === "all" ? null : tab.value;
    const { data } = await issuesService.list(org.value, status);
    if (current !== request) return;
    issues.value = data.list;
    failed.value = false;
  } catch {
    if (current !== request) return;
    issues.value = [];
    failed.value = true;
    toast({ variant: "error", message: raw("Issues could not be loaded") });
  } finally {
    if (current === request) loading.value = false;
  }
};

const setStatus = async (issue: Issue, status: IssueStatus) => {
  saving.value = issue.id;
  try {
    await issuesService.setStatus(org.value, issue.id, status);
    await load();
  } catch {
    toast({ variant: "error", message: raw("The issue could not be updated") });
  } finally {
    saving.value = null;
  }
};

const open = (issue: Issue) =>
  router.push({
    name: "addonIssue",
    params: { id: issue.id },
    query: { org_identifier: org.value },
  });

onMounted(load);
watch([tab, org], load);

const columns = computed<OTableColumnDef<Issue>[]>(() => [
  {
    id: "title",
    header: raw("Issue"),
    accessorKey: "title",
    sortable: true,
    autoWidth: true,
    fillRemaining: true,
    minSize: 320,
  },
  { id: "status", header: raw("Status"), accessorKey: "status", size: 200 },
  { id: "stream_name", header: raw("Source"), accessorKey: "stream_name", size: 140 },
  {
    id: "event_count",
    header: raw("Events"),
    accessorKey: "event_count",
    sortable: true,
    size: 100,
  },
  {
    id: "first_seen",
    header: raw("First seen"),
    accessorKey: "first_seen",
    sortable: true,
    size: 150,
  },
  {
    id: "last_seen",
    header: raw("Last seen"),
    accessorKey: "last_seen",
    sortable: true,
    size: 150,
  },
  { id: "actions", header: raw(""), accessorFn: () => "", size: 170 },
]);
</script>
