<script setup lang="ts">
// Minimal example: asks on every full page load. Persist the visitor's choice in a real app.
const { $slimlytics } = useNuxtApp();
const open = ref(true);
const choose = (granted: boolean) => {
  $slimlytics.consent(granted ? 'granted' : 'denied');
  open.value = false;
};
</script>

<template>
  <aside v-if="open" aria-label="Analytics consent">
    <p>Allow cookieless, privacy-friendly analytics?</p>
    <button type="button" @click="choose(true)">Allow</button>
    <button type="button" @click="choose(false)">Decline</button>
  </aside>
</template>
