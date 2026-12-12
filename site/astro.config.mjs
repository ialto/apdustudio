// ApduStudio's documentation site, https://ialto.github.io/apdustudio/: Astro and Starlight, built by
// .github/workflows/pages.yml at each release. The pages come from the repository's Markdown (scripts/sync-docs.mjs,
// run before `astro build` and `astro dev`); the home is src/content/docs/index.mdx.
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import starlightLinksValidator from 'starlight-links-validator';
import { BASE, GROUPS, REPO, SITE } from './site.config.mjs';

// The picture a shared link shows (public/og.jpg, from scripts/screenshots.mjs)
const preview = [
  ['og:image', `${SITE}${BASE}/og.jpg`],
  ['og:image:width', '1200'],
  ['og:image:height', '630'],
  ['og:image:alt', 'ApduStudio: every APDU, checked and decoded. Its window after a run of a script on the demo card.'],
].map(([property, content]) => ({ tag: 'meta', attrs: { property, content } }));

export default defineConfig({
  site: SITE,
  base: BASE,
  trailingSlash: 'always',
  build: { format: 'directory' },
  integrations: [
    starlight({
      title: 'ApduStudio',
      description:
        'A tool for testing smart cards through PC/SC, on Windows, Linux and macOS: send APDUs, run scripts that check each answer, and read every byte decoded.',
      logo: { src: './src/generated/icon.svg', alt: 'ApduStudio' },
      favicon: '/favicon.svg',
      head: preview,
      social: [{ icon: 'github', label: 'GitHub', href: REPO }],
      customCss: ['./src/styles/apdustudio.css'],
      // The home's head (src/components/Hero.astro); the lines at the foot of every page and the magnifier of the
      // screenshots (src/components/Footer.astro)
      components: { Hero: './src/components/Hero.astro', Footer: './src/components/Footer.astro' },
      lastUpdated: false,
      sidebar: [
        ...GROUPS.map((group, i) => ({
          label: group.label,
          items: [
            // The README's "Try it", on the home
            ...(i === 0 ? [{ label: 'Try it', link: '/#try-it' }] : []),
            ...group.pages.map((page) => ({ label: page.label, slug: page.slug })),
          ],
        })),
      ],
      plugins: [starlightLinksValidator()],
    }),
  ],
});
