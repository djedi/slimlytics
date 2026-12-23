<script setup lang="ts">
const { $slimlytics } = useNuxtApp();
// Optional custom event.
const startTrial = () => $slimlytics.event('signup_click', { plan: 'pro' });
</script>

<template>
  <section>
    <h1>Pricing</h1>
    <button type="button" @click="startTrial">Start trial</button>
  </section>
</template>
