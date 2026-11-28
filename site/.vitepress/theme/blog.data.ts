import { createContentLoader } from "vitepress";

import { formatPostDate, isoPostDate } from "./blog-date";

/** One entry on the blog index. */
export interface Post {
  title: string;
  url: string;
  description: string;
  author: string;
  /** `YYYY-MM-DD`. */
  date: string;
  /** The date as shown, for example "28 November 2026". */
  dateLabel: string;
}

declare const data: Post[];
export { data };

/**
 * Lists every post under `blog/`, newest first. A post is any Markdown file
 * there except the index; its title, description, author, and date come from
 * its front matter, so publishing a post needs no change here. A post without
 * a date fails the build instead of sorting silently to the wrong place.
 */
export default createContentLoader("blog/*.md", {
  transform(pages): Post[] {
    return pages
      .filter((page) => page.url !== "/blog/")
      .map(({ url, frontmatter }) => {
        if (!frontmatter.date) {
          throw new Error(`${url}: a blog post needs a date in its front matter`);
        }
        return {
          title: String(frontmatter.title ?? ""),
          url,
          description: String(frontmatter.description ?? ""),
          author: String(frontmatter.author ?? ""),
          date: isoPostDate(frontmatter.date),
          dateLabel: formatPostDate(frontmatter.date),
        };
      })
      .sort((a, b) => b.date.localeCompare(a.date));
  },
});
