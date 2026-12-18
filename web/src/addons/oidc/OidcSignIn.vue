<!-- This file is part of a fork of OpenObserve and is not part of the upstream project.
Licensed under the GNU Affero General Public License, version 3 or later. -->

<!--
  Single sign-on on the login page: the button that starts it, the message of a
  refused one, and the last step of a finished one (the callback returns here
  with the account in the URL fragment; the session cookie is already set).
-->
<template>
  <p v-if="finishing" class="py-3 text-center" data-test="addon-oidc-finishing">
    {{ raw("Signing you in…") }}
  </p>
  <div v-else>
    <OBanner
      v-if="error"
      variant="error"
      icon="error"
      dense
      class="mb-3"
      :content="raw(error)"
      data-test="addon-oidc-error"
    />
    <div v-if="provider" class="flex justify-center pb-3">
      <OButton
        data-test="addon-oidc-sign-in"
        variant="outline"
        size="sm-action"
        block
        type="button"
        @click="start"
      >
        {{ raw(`Sign in with ${provider}`) }}
      </OButton>
    </div>
  </div>
</template>

<script setup lang="ts">
import { onMounted, ref } from "vue";
import { useStore } from "vuex";
import OButton from "@/lib/core/Button/OButton.vue";
import OBanner from "@/lib/feedback/Banner/OBanner.vue";
import http from "@/services/http";
import { raw } from "@/types/i18n";
import { redirectUser } from "@/utils/common";
import {
  b64EncodeStandard,
  useLocalCurrentUser,
  useLocalOrganization,
  useLocalUserInfo,
} from "@/utils/zincutils";
import { errorText, readFragment, userInfoOf, type OidcWho } from "./oidcSignIn";

const store = useStore();

const provider = ref("");
const error = ref<string | null>(null);
const finishing = ref(false);

function start() {
  window.location.href = `${store.state.API_ENDPOINT}/auth/oidc/login`;
}

/** Writes what a password sign-in writes, then loads the app, which picks the organization. */
function finish(who: OidcWho) {
  const info = userInfoOf(who);
  useLocalUserInfo(b64EncodeStandard(JSON.stringify(info)));
  store.dispatch("setUserInfo", info);
  useLocalCurrentUser(JSON.stringify(info));
  store.dispatch("setCurrentUser", info);

  // An organization remembered for another user of this browser must not carry over.
  const localOrg: any = useLocalOrganization();
  if (localOrg.value && localOrg.value.user_email !== info.email) useLocalOrganization("");

  const redirectURI = window.sessionStorage.getItem("redirectURI");
  window.sessionStorage.removeItem("redirectURI");
  redirectUser(redirectURI);
}

onMounted(async () => {
  const who = readFragment(window.location.hash);
  if (who) {
    finishing.value = true;
    finish(who);
    return;
  }
  error.value = errorText(new URLSearchParams(window.location.search).get("oidc_error"));
  try {
    const { data } = await http().get("/auth/oidc/config");
    if (data?.enabled) provider.value = data.name || "SSO";
  } catch {
    // Without an answer the page stays what it was: the password form.
  }
});
</script>
