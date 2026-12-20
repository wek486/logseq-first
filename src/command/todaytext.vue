<script setup lang="ts">
import { ref } from "vue";

const today = new Date();
const dateLabel = new Intl.DateTimeFormat("zh-CN", {
  year: "numeric",
  month: "long",
  day: "numeric",
  weekday: "long",
}).format(today);

const content = ref("");
</script>

<template>
  <main class="journal" aria-labelledby="journal-title">
    <section class="journal-page">
      <header class="journal-header">
        <h1 id="journal-title">{{ dateLabel }}</h1>
        <span class="journal-label">今日日记</span>
      </header>

      <ul class="journal-blocks">
        <li class="journal-block">
          <textarea
            v-model="content"
            class="journal-input"
            aria-label="日记正文"
            placeholder="写下今天的想法…"
            rows="3"
          ></textarea>
        </li>
      </ul>
    </section>
  </main>
</template>

<style>
body {
  margin: 0;
}
</style>

<style scoped>
.journal {
  --page-bg: #171e2b;
  --text: #eef1f8;
  --muted: #a9b6cc;
  --line: #3a465a;
  --accent: #9cbbf4;

  min-height: 100vh;
  background-color: var(--page-bg);
  color: var(--text);
  color-scheme: dark;
  font-family: "Segoe UI", "Microsoft YaHei", sans-serif;
}

.journal-page {
  box-sizing: border-box;
  max-width: 800px;
  margin-inline: auto;
  padding: 72px clamp(20px, 5vw, 48px) 56px;
}

.journal-header {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px 24px;
  padding-bottom: 18px;
  border-bottom: 1px solid var(--line);
}

.journal-header h1 {
  margin: 0;
  font-size: clamp(1.5rem, 4vw, 2.125rem);
  font-weight: 650;
  line-height: 1.35;
  letter-spacing: -0.025em;
}

.journal-label {
  color: var(--muted);
  font-size: 0.875rem;
}

.journal-blocks {
  margin: 24px 0 0;
  padding-inline-start: 22px;
}

.journal-block::marker {
  color: var(--accent);
}

.journal-input {
  box-sizing: border-box;
  width: 100%;
  padding: 4px 8px;
  resize: vertical;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: inherit;
  caret-color: var(--accent);
  font: inherit;
  line-height: 1.7;
  vertical-align: top;
}

.journal-input::placeholder {
  color: var(--muted);
}

.journal-input:focus-visible {
  outline: 1px solid var(--accent);
  outline-offset: 2px;
}
</style>