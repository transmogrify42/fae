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

const group = (label, ...items) => ({ label, items });
const pages = (folder, ...names) => names.map((name) => `${folder}/${name}`);

// Where pages were before.
const moved = {
  "develop/building": "development/building",
  "develop/messages": "development/protocol",
  "develop/protocol": "development/protocol",
  "develop/releasing": "development/releasing",
  "develop/testing": "development/testing",
  "many-servers/files-that-follow": "administration/clusters/gateway",
  "many-servers/kubernetes": "administration/clusters/kubernetes",
  "many-servers/power": "administration/clusters/autoscaling",
  "many-servers/several-servers": "administration/clusters/gateway",
  "reference/gpus": "administration/server/gpu-drivers",
  "reference/settings-files": "reference/configuration-files",
  "reference/troubleshooting": "troubleshooting",
  "reference/what-works": "reference/compatibility",
  "servers/api": "administration/server/api",
  "servers/audit": "administration/security/audit-log",
  "servers/certificates": "administration/server/certificates",
  "servers/chat-rooms": "collaboration/chat",
  "servers/console": "administration/server/admin-console",
  "servers/desktop-kinds": "administration/server/desktop-types",
  "servers/policies": "administration/security/policies",
  "servers/recordings": "administration/security/recording-settings",
  "servers/setup": "administration/server/setup",
  "servers/watermarks": "administration/security/watermarks",
  "sign-in/kerberos": "administration/users/authentication/kerberos",
  "sign-in/managed-computers": "administration/security/policies",
  "sign-in/openid": "administration/users/authentication/oauth",
  "sign-in/overview": "administration/server/setup",
  "sign-in/personal-certificates": "administration/users/authentication/pki",
  "sign-in/saml": "administration/users/authentication/saml",
  "desktops/accessibility": "reference/shortcuts",
  "use/accessibility": "reference/shortcuts",
  "use/agents": "desktops/agents",
  "use/apps": "desktops/single-apps",
  "use/connecting": "start/first-desktop",
  "use/devices": "desktops/devices",
  "use/files": "desktops/files",
  "use/open-desktop": "desktops/managing",
  "use/people": "collaboration/sharing",
  "use/recordings": "desktops/recordings",
  "use/service": "desktops/managing",
  "use/sharing": "collaboration/sharing",
  "use/signing-in": "start/first-desktop",
  "use/window": "desktops/display",
};

export default defineConfig({
  site: "https://transmogrify42.github.io",
  base: "/fae",
  redirects: Object.fromEntries(Object.entries(moved).map(([from, to]) => [`/${from}`, `/fae/${to}/`])),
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
        group("Getting Started", ...pages("start", "install", "first-desktop")),
        group(
          "Virtual Desktops",
          ...pages("desktops", "managing", "display", "files", "devices", "recordings", "agents", "single-apps"),
        ),
        group("Collaboration", ...pages("collaboration", "sharing", "chat", "calls", "drawing")),
        group(
          "Administration",
          group(
            "Server",
            ...pages("administration/server", "setup", "certificates", "gpu-drivers", "desktop-types", "admin-console", "api"),
          ),
          group(
            "Users",
            group(
              "Authentication",
              ...pages("administration/users/authentication", "oauth", "pki", "password", "ssh-keys", "saml", "kerberos"),
            ),
            ...pages("administration/users", "managing-users", "groups"),
          ),
          group(
            "Security",
            ...pages("administration/security", "policies", "watermarks", "clipboard-history", "recording-settings", "audit-log"),
          ),
          group("Clusters", ...pages("administration/clusters", "gateway", "autoscaling", "kubernetes")),
        ),
        "performance",
        "troubleshooting",
        group(
          "Reference",
          ...pages("reference", "commands", "policies", "shortcuts", "configuration-files", "ports", "compatibility"),
        ),
        group("Development", ...pages("development", "building", "testing", "protocol", "releasing")),
      ],
    }),
  ],
});
