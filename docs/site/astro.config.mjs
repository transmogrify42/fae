import starlight from "@astrojs/starlight";
import { defineConfig } from "astro/config";
import links from "starlight-links-validator";

// Policies have the colors of code too.
const cedar = {
  name: "cedar",
  scopeName: "source.cedar",
  patterns: [
    { match: "//.*$", name: "comment.line" },
    { match: '"[^"]*"', name: "string.quoted" },
    { match: "@[a-z]+", name: "entity.name.function" },
    { match: "\\b(permit|forbid|when|unless|in|is|has|like|if|then|else)\\b", name: "keyword.control" },
    { match: "\\b(principal|action|resource|context)\\b", name: "variable.language" },
    { match: "\\b([0-9]+|true|false)\\b", name: "constant.numeric" },
  ],
};

const folder = (label, directory) => ({ label, items: [{ autogenerate: { directory } }] });

export default defineConfig({
  site: "https://transmogrify42.github.io",
  base: "/fae",
  integrations: [
    starlight({
      title: "Fae",
      description: "Open-source GPU virtual desktops",
      social: [
        { icon: "github", label: "GitHub", href: "https://github.com/transmogrify42/fae" },
      ],
      editLink: { baseUrl: "https://github.com/transmogrify42/fae/edit/main/docs/site/" },
      customCss: ["./src/site.css"],
      expressiveCode: {
        shiki: { langs: [cedar] },
        defaultProps: { wrap: true, frame: "none", overridesByLang: { "toml,cedar,dockerfile": { frame: "auto" } } },
        styleOverrides: {
          borderRadius: "0.625rem",
          borderColor: "var(--sl-color-hairline-light)",
          codeFontSize: "0.8125rem",
          frames: { shadowColor: "transparent" },
        },
      },
      // Every link has to lead somewhere.
      plugins: [links()],
      sidebar: [
        folder("Get started", "start"),
        folder("Use a desktop", "use"),
        folder("Set up a server", "servers"),
        folder("Sign-in", "sign-in"),
        folder("Many servers", "many-servers"),
        folder("Reference", "reference"),
        folder("Develop", "develop"),
      ],
    }),
  ],
});
