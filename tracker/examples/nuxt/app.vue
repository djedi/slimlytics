<script setup lang="ts">
const config = useRuntimeConfig().public.slimlytics;
const requireConsent = String(config.requireConsent) === 'true' && String(config.disabled) !== 'true';
</script>

<template>
  <nav><NuxtLink to="/">Home</NuxtLink> · <NuxtLink to="/pricing">Pricing</NuxtLink></nav>
  <main><NuxtPage /></main>
  <ClientOnly><ConsentBanner v-if="requireConsent" /></ClientOnly>
</template>
