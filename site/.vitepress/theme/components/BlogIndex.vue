<script setup lang="ts">
import { withBase } from "vitepress";

import { data as posts } from "../blog.data";

/**
 * The blog index: one card per post, newest first. The list comes from the
 * posts' front matter, so a new file under `blog/` appears here on its own.
 */
</script>

<template>
  <ul v-if="posts.length" class="cl-post-list">
    <li v-for="post in posts" :key="post.url">
      <a class="cl-post-card" :href="withBase(post.url)">
        <span class="cl-post-card__meta">
          <time :datetime="post.date">{{ post.dateLabel }}</time>
          <template v-if="post.author"> · {{ post.author }}</template>
        </span>
        <strong class="cl-post-card__title">{{ post.title }}</strong>
        <span v-if="post.description" class="cl-post-card__excerpt">
          {{ post.description }}
        </span>
        <span class="cl-post-card__more">Read the post <span aria-hidden="true">→</span></span>
      </a>
    </li>
  </ul>
  <p v-else>No posts yet.</p>
</template>
