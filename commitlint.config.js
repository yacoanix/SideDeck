export default {
  extends: ["@commitlint/config-conventional"],
  rules: {
    "scope-enum": [
      2,
      "always",
      [
        "editor",
        "tray",
        "server",
        "sensors",
        "actions",
        "pairing",
        "panel",
        "android",
        "security",
        "core",
        "i18n",
        "theme",
        "release",
        "deps",
        "ci",
        "docs",
      ],
    ],
    "scope-empty": [0],
    // Squash-merge bodies list PR bullets that are often long; keep header limits only.
    "body-max-line-length": [0],
    "footer-max-line-length": [0],
  },
};
