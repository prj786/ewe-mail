// The Vite dev server scripts/mock-shots.sh runs: the app's own config with
// file watching and HMR off. A file written anywhere in the tree while shots
// are taken (Rust sources saved next door, cargo writing target/) must not
// make Vite reload the page in the middle of a shot (Komble's lesson, kept
// by ewe Settings' shooter).
import base from "../vite.config.js";

export default {
  ...base,
  server: { ...base.server, watch: null, hmr: false }
};
