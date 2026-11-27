// Browser-only stand-in for the Tauri backend, so the UI can be opened (and
// screenshotted) with `npm run dev`: http://localhost:5178/?mock=1
// Never loaded inside Tauri. Everyone in here is made up.

const handlers = {
  de_prefs: () => null,
  theme_tokens: () => {
    throw new Error("no ewe-theme in the browser");
  },
  take_launch: () => null
};

export function install(params) {
  const trace = params.get("trace") === "1";
  window.__EWE_MAIL_MOCK__ = {
    async invoke(cmd, args) {
      if (trace) console.debug("invoke", cmd, args);
      const h = handlers[cmd];
      if (!h) throw new Error(`devmock: no handler for ${cmd}`);
      return h(args || {});
    },
    async listen() {
      return () => {};
    }
  };
}
