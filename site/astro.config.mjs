// ApduStudio's documentation site, https://ialto.github.io/apdustudio/: Astro and Starlight, built by
// .github/workflows/pages.yml when it is run, apart from the releases. The pages come from the repository's Markdown (scripts/sync-docs.mjs,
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
  ['og:image:alt', 'ApduStudio, a smart tool for smart cards: its window after a run of a script on the demo card.'],
].map(([property, content]) => ({ tag: 'meta', attrs: { property, content } }));

// The text's fonts, asked for with the page rather than after its styles: no change of font as it shows
const fonts = ['ubuntu-regular', 'ubuntu-medium'].map((name) => ({
  tag: 'link',
  attrs: { rel: 'preload', href: `${BASE}/fonts/${name}.woff2`, as: 'font', type: 'font/woff2', crossorigin: '' },
}));

export default defineConfig({
  site: SITE,
  base: BASE,
  trailingSlash: 'always',
  build: { format: 'directory' },
  integrations: [
    starlight({
      title: 'ApduStudio',
      description:
        'A tool for testing smart cards through a PC/SC reader or an Android phone, on Windows, Linux and macOS: send APDUs, run scripts that check each answer, and read every byte decoded.',
      logo: { src: './src/generated/icon.svg', alt: 'ApduStudio' },
      favicon: '/favicon.svg',
      head: [...preview, ...fonts],
      social: [{ icon: 'github', label: 'GitHub', href: REPO }],
      customCss: ['./src/styles/apdustudio.css'],
      // Code as code: no terminal window drawn around a shell command
      expressiveCode: { defaultProps: { frame: 'code' } },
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
      // The home's link to its "Try it": that heading comes from the README (src/generated/try-it.md), which the
      // validator doesn't read, though the page has it
      plugins: [starlightLinksValidator({ exclude: ['#try-it'] })],
    }),
  ],
});
