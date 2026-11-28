<script setup lang="ts">
import { computed } from "vue";
import { useData, withBase } from "vitepress";

import { formatPostDate, isoPostDate } from "../blog-date";

/**
 * The line above a blog post's title: a link back to the index, the date, and
 * the author. It renders only on post pages, so the layout can place it on
 * every page without checking the path itself.
 */
const { page, frontmatter } = useData();

const isPost = computed(() => {
  const path = page.value.relativePath;
  return path.startsWith("blog/") && path !== "blog/index.md";
});

const date = computed(() => {
  const value = frontmatter.value.date;
  return value ? { iso: isoPostDate(value), label: formatPostDate(value) } : null;
});
</script>

<template>
  <div v-if="isPost" class="cl-post-meta">
    <a class="cl-post-meta__back" :href="withBase('/blog/')">
      <span aria-hidden="true">←</span> Blog
    </a>
    <time v-if="date" :datetime="date.iso">{{ date.label }}</time>
    <span v-if="frontmatter.author">{{ frontmatter.author }}</span>
  </div>
</template>
