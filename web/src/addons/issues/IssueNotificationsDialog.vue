<!-- This file is part of a fork of OpenObserve and is not part of the upstream project.
Licensed under the GNU Affero General Public License, version 3 or later. -->

<!--
  Who is told about a new issue and about a resolved issue that came back. The
  choices are the organization's alert destinations, so a channel such as
  Telegram is set up once and serves alerts and issues alike.
-->
<template>
  <ODialog
    :open="open"
    size="sm"
    :title="raw('Issue notifications')"
    :primary-button-label="raw('Save')"
    :secondary-button-label="raw('Cancel')"
    :primary-button-loading="saving"
    :primary-button-disabled="loading"
    data-test="addon-issue-notifications"
    @update:open="emit('update:open', $event)"
    @click:secondary="emit('update:open', false)"
    @click:primary="save"
  >
    <div class="flex flex-col gap-4">
      <div class="flex flex-col gap-1">
        <span class="text-sm font-medium">{{ raw("Send to") }}</span>
        <OSelect
          v-model="destinations"
          multiple
          searchable
          :options="choices"
          :placeholder="raw('Choose alert destinations')"
          data-test="addon-issue-notifications-destinations"
        />
        <span class="text-text-secondary text-sm">
          {{
            raw(
              choices.length
                ? "Destinations are managed under Alert destinations."
                : "This organization has no alert destination yet. Add one under Alert destinations.",
            )
          }}
        </span>
      </div>
      <OSwitch
        v-model="onNew"
        :label="raw('A new issue')"
        data-test="addon-issue-notifications-new"
      />
      <OSwitch
        v-model="onRegression"
        :label="raw('A resolved issue that is seen again')"
        data-test="addon-issue-notifications-regression"
      />
      <span class="text-text-secondary text-sm" data-test="addon-issue-notifications-summary">
        {{ raw(summary) }}
      </span>
    </div>
  </ODialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useStore } from "vuex";

import OSelect from "@/lib/forms/Select/OSelect.vue";
import OSwitch from "@/lib/forms/Switch/OSwitch.vue";
import { toast } from "@/lib/feedback/Toast/useToast";
import ODialog from "@/lib/overlay/Dialog/ODialog.vue";
import { raw } from "@/types/i18n";

import {
  destinationChoices,
  issueNotificationsService,
  settingsSummary,
} from "./issueNotifications";

const props = defineProps<{ open: boolean }>();
const emit = defineEmits<{ (e: "update:open", value: boolean): void }>();

const store = useStore();
const org = computed<string>(() => store.state.selectedOrganization?.identifier ?? "");

const loading = ref(false);
const saving = ref(false);
const choices = ref<string[]>([]);
const destinations = ref<string[]>([]);
const onNew = ref(true);
const onRegression = ref(true);

const summary = computed(() =>
  settingsSummary({
    destinations: destinations.value,
    on_new: onNew.value,
    on_regression: onRegression.value,
  }),
);

async function load() {
  loading.value = true;
  try {
    const [saved, listed] = await Promise.all([
      issueNotificationsService.get(org.value),
      issueNotificationsService.destinations(org.value),
    ]);
    destinations.value = saved.data.destinations ?? [];
    onNew.value = saved.data.on_new;
    onRegression.value = saved.data.on_regression;
    choices.value = destinationChoices(listed.data?.list ?? listed.data, destinations.value);
  } catch {
    toast({ variant: "error", message: raw("The notification settings could not be loaded") });
    emit("update:open", false);
  } finally {
    loading.value = false;
  }
}

async function save() {
  saving.value = true;
  try {
    await issueNotificationsService.set(org.value, {
      destinations: destinations.value,
      on_new: onNew.value,
      on_regression: onRegression.value,
    });
    toast({ variant: "success", message: raw("Issue notifications saved") });
    emit("update:open", false);
  } catch (error: any) {
    const message = error?.response?.data?.message;
    toast({
      variant: "error",
      message: raw(
        typeof message === "string" && message
          ? message
          : "The notification settings could not be saved",
      ),
    });
  } finally {
    saving.value = false;
  }
}

watch(
  () => props.open,
  (open) => {
    if (open) void load();
  },
  { immediate: true },
);
</script>
