// The loader of a page that `cargo elegance web` made. It is inlined in `index.html`, with `CONFIG`
// replaced by what the build made: the names of the files (they carry a hash of their content) and
// how big they are once decoded.
//
//   - picks the build: WebGPU where the browser gives an adapter, WebGL where it does not (and where
//     there is no `navigator.gpu` at all, which is also every address that is not a secure page);
//   - starts the download at once from what it can know without asking (no `navigator.gpu`, or what
//     the last visit found), and only after asking the browser when it cannot, so that it never
//     downloads a build it does not use;
//   - fetches the files that the first frame needs (fonts) at the same time, and starts the program when they are
//     here (a while at most), so that its first frame has its text;
//   - shows how much of the wasm has come, and takes that away when the program says it has started.
(function () {
  "use strict";

  var config = /*CONFIG*/ null;
  var root = document.documentElement;
  var bar = document.getElementById("elegance-bar");
  var failure = document.getElementById("elegance-error");

  function mark(name) {
    try {
      performance.mark("elegance:" + name);
    } catch (_) {}
  }

  function say(message) {
    root.dataset.elegance = "failed";

    if (bar) bar.remove();

    failure.textContent = message;
    failure.hidden = false;
  }

  function progress(fraction) {
    if (bar) bar.style.transform = "scaleX(" + Math.min(1, Math.max(0.02, fraction)) + ")";
  }

  mark("page-script");

  if (typeof WebAssembly !== "object") {
    say("This page needs a newer browser: it has no WebAssembly.");

    return;
  }

  // The download of a build: its glue as a module, and its wasm as a response whose body is counted.
  function start(kind) {
    var build = config.builds[kind];
    var controller = new AbortController();
    var seen = 0;
    // The wasm is what the first frame waits for: it asks for the high priority that Chromium gives a
    // fetch of this kind anyway, and that other engines may not.
    var response = fetch(build.wasm, { signal: controller.signal, priority: "high" }).then(function (reply) {
      if (!reply.ok || !reply.body) return reply;

      var counter = new TransformStream({
        transform: function (chunk, out) {
          seen += chunk.byteLength;

          progress(seen / build.bytes);
          out.enqueue(chunk);
        },
      });

      return new Response(reply.body.pipeThrough(counter), {
        status: 200,
        headers: { "Content-Type": "application/wasm" },
      });
    });
    var module = import(build.js);

    // A download that is given up must not report: nothing waits for it.
    response.catch(function () {});
    module.catch(function () {});

    return {
      kind: kind,
      module: module,
      response: response,
      abort: function () {
        controller.abort();
      },
    };
  }

  function remembered() {
    try {
      return localStorage.getItem("elegance.graphics");
    } catch (_) {
      return null;
    }
  }

  function remember(kind) {
    try {
      localStorage.setItem("elegance.graphics", kind);
    } catch (_) {}
  }

  // The first frame is on the canvas two frames after the program says it has started.
  function started() {
    return new Promise(function (resolve) {
      function look() {
        if (root.dataset.elegance) resolve();
        else requestAnimationFrame(look);
      }

      look();
    });
  }

  // The files that the program needs for its first frame (the fonts it draws text with): fetched at once, in
  // `elegance_early` by the address, where the program takes them from before it lays anything out. A file
  // that does not come is fetched by the program, as any other.
  function fetchEarly() {
    var early = {};

    window.elegance_early = early;

    return Promise.all(
      (config.early || []).map(function (path) {
        return fetch(path)
          .then(function (reply) {
            return reply.ok ? reply.arrayBuffer() : null;
          })
          .then(function (bytes) {
            if (bytes) early[path] = bytes;
          })
          .catch(function () {});
      }),
    );
  }

  async function run() {
    var earlyDone = fetchEarly();

    var both = !!config.builds.webgl;
    var hasGpu = !!navigator.gpu;
    var hint = remembered();
    var guess = !both
      ? "gpu"
      : !hasGpu
        ? "webgl"
        : hint === "gpu" || hint === "webgl"
          ? hint
          : null;
    var download = guess ? start(guess) : null;

    progress(0.02);

    if (both && hasGpu) {
      var adapter = null;

      try {
        adapter = await navigator.gpu.requestAdapter();
      } catch (_) {}

      var actual = adapter ? "gpu" : "webgl";

      remember(actual);

      // What was guessed was wrong: the download is given up for the right one.
      if (download && download.kind !== actual) {
        download.abort();

        download = null;
      }

      if (!download) download = start(actual);
    }

    mark("build-" + download.kind);

    var glue = await download.module;
    var wasm = await download.response;

    mark("downloaded");

    // The program lays out its first frame with them, so they are waited for, for a while: they are the
    // smaller download and started with the program, and a font that is late draws its text late.
    await Promise.race([
      earlyDone,
      new Promise(function (resolve) {
        setTimeout(resolve, 2000);
      }),
    ]);
    mark("early-ready");

    // The program starts itself: its `main` runs when the module is made.
    await glue.default({ module_or_path: wasm });
    mark("module-ready");
    await started();

    if (bar) {
      requestAnimationFrame(function () {
        requestAnimationFrame(function () {
          bar.remove();
        });
      });
    }
  }

  run().catch(function (error) {
    console.error(error);
    say(String(error && error.message ? error.message : error));
  });
})();
