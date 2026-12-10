(function () {
  "use strict";

  const root = document.documentElement;
  const themeBtn = document.getElementById("theme-toggle");
  const menuBtn = document.getElementById("menu-toggle");
  const sidebar = document.getElementById("sidebar");
  const globalSearch = document.getElementById("global-search");
  const searchPanel = document.getElementById("search-panel");
  const searchTitle = document.getElementById("search-results-title");
  const searchList = document.getElementById("search-results-list");
  const clearSearchBtn = document.getElementById("clear-search");
  const stdlibFilter = document.getElementById("stdlib-filter");
  const stdlibSummary = document.getElementById("stdlib-summary");
  const nsTabs = document.getElementById("ns-tabs");
  const stdlibContainer = document.getElementById("stdlib-container");

  // Theme management
  function applyTheme(theme) {
    if (theme === "dark") {
      root.setAttribute("data-theme", "dark");
      themeBtn.textContent = "Light";
    } else {
      root.removeAttribute("data-theme");
      themeBtn.textContent = "Dark";
    }
  }

  try {
    const saved = localStorage.getItem("cadmium-docs-theme");
    if (saved) {
      applyTheme(saved);
    } else if (window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches) {
      applyTheme("dark");
    }
  } catch (_err) {
    // ignore storage access issues
  }

  themeBtn.addEventListener("click", function () {
    const next = root.getAttribute("data-theme") === "dark" ? "light" : "dark";
    applyTheme(next);
    try {
      localStorage.setItem("cadmium-docs-theme", next);
    } catch (_err) {
      // ignore storage errors
    }
  });

  // Mobile sidebar drawer
  menuBtn.addEventListener("click", function () {
    const open = sidebar.classList.toggle("open");
    menuBtn.setAttribute("aria-expanded", String(open));
  });

  sidebar.querySelectorAll("a").forEach(function (link) {
    link.addEventListener("click", function () {
      sidebar.classList.remove("open");
      menuBtn.setAttribute("aria-expanded", "false");
    });
  });

  // Inline copy buttons (in-place text change, no toast popups)
  document.querySelectorAll(".code-block").forEach(function (block) {
    const btn = block.querySelector(".copy-btn");
    const codeEl = block.querySelector("pre code");
    if (!btn || !codeEl) {
      return;
    }
    btn.addEventListener("click", function () {
      const text = codeEl.textContent || "";
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).then(function () {
          btn.textContent = "Copied";
          window.setTimeout(function () {
            btn.textContent = "Copy";
          }, 1400);
        });
      }
    });
  });

  // Lightweight tokenizer-based syntax highlighting for Cadmium and Rust code blocks
  function escapeHtml(s) {
    return s
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;");
  }

  function highlightLine(line) {
    const tokenRe =
      /(\/\/.*$|b?"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\b(?:fn|let|shared|if|else|while|return|break|continue|true|false|null|use|pub|struct|impl|for|in)\b|\b\d+(?:\.\d+)?\b|\b(?:cadm)\b)/g;
    let out = "";
    let last = 0;
    let match;
    while ((match = tokenRe.exec(line)) !== null) {
      if (match.index > last) {
        out += escapeHtml(line.slice(last, match.index));
      }
      const tok = match[0];
      let cls = "";
      if (tok.startsWith("//")) {
        cls = "tok-com";
      } else if (tok.startsWith('"') || tok.startsWith('b"') || tok.startsWith("'")) {
        cls = "tok-str";
      } else if (/^\d/.test(tok)) {
        cls = "tok-num";
      } else if (tok === "cadm") {
        cls = "tok-fn";
      } else {
        cls = "tok-kw";
      }
      out += '<span class="' + cls + '">' + escapeHtml(tok) + "</span>";
      last = tokenRe.lastIndex;
    }
    if (last < line.length) {
      out += escapeHtml(line.slice(last));
    }
    return out;
  }

  document.querySelectorAll("pre code.lang-cadmium, pre code.lang-rust").forEach(function (el) {
    const lines = (el.textContent || "").split("\n");
    el.innerHTML = lines.map(highlightLine).join("\n");
  });

  // Flatten hierarchical stdlib tree
  const stdlibTree = window.CADMIUM_STDLIB || { name: "cadm", doc: "", functions: [], namespaces: {} };
  const groups = [];
  const allEntries = [];

  function collectGroups(node, prefix) {
    const fns = (node.functions || []).map(function (fn) {
      const fullPath = prefix ? prefix + "." + fn.name : fn.name;
      return {
        name: fn.name,
        fullPath: fullPath,
        signature: fn.signature,
        doc: fn.doc || "",
        groupKey: prefix || "root",
      };
    });
    if (fns.length > 0 || prefix) {
      groups.push({
        key: prefix || "root",
        title: prefix ? "cadm." + prefix : "cadm (root functions)",
        doc: node.doc || "",
        functions: fns,
      });
    }
    fns.forEach(function (f) {
      allEntries.push(f);
    });
    const childNames = Object.keys(node.namespaces || {}).sort();
    childNames.forEach(function (childName) {
      const child = node.namespaces[childName];
      const nextPrefix = prefix ? prefix + "." + childName : childName;
      collectGroups(child, nextPrefix);
    });
  }

  collectGroups(stdlibTree, "");

  let activeTab = "all";
  let filterText = "";

  function renderTabs() {
    nsTabs.innerHTML = "";
    const makeTab = function (key, label) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "ns-tab" + (activeTab === key ? " active" : "");
      btn.textContent = label;
      btn.addEventListener("click", function () {
        activeTab = key;
        renderTabs();
        renderStdlib();
      });
      nsTabs.appendChild(btn);
    };

    makeTab("all", "All (" + groups.length + ")");
    groups.forEach(function (g) {
      makeTab(g.key, g.key === "root" ? "root" : g.key);
    });
  }

  function renderStdlib() {
    const q = filterText.trim().toLowerCase();
    stdlibContainer.innerHTML = "";
    let visibleFnCount = 0;
    let visibleGroupCount = 0;

    groups.forEach(function (g) {
      if (activeTab !== "all" && activeTab !== g.key) {
        return;
      }
      const matched = g.functions.filter(function (fn) {
        if (!q) {
          return true;
        }
        return (
          fn.fullPath.toLowerCase().includes(q) ||
          fn.signature.toLowerCase().includes(q) ||
          fn.doc.toLowerCase().includes(q) ||
          g.doc.toLowerCase().includes(q)
        );
      });
      if (matched.length === 0) {
        return;
      }

      visibleGroupCount += 1;
      visibleFnCount += matched.length;

      const block = document.createElement("div");
      block.className = "ns-block";
      block.id = "ns-" + g.key.replace(/\./g, "-");

      const heading = document.createElement("div");
      heading.className = "ns-heading";
      const h3 = document.createElement("h3");
      h3.textContent = g.title;
      const meta = document.createElement("span");
      meta.className = "ns-meta";
      meta.textContent = matched.length + (matched.length === 1 ? " function" : " functions");
      heading.appendChild(h3);
      heading.appendChild(meta);
      block.appendChild(heading);

      if (g.doc) {
        const desc = document.createElement("p");
        desc.className = "ns-desc";
        desc.textContent = g.doc;
        block.appendChild(desc);
      }

      const tableWrap = document.createElement("div");
      tableWrap.className = "table-wrap";
      const table = document.createElement("table");
      table.innerHTML =
        "<thead><tr><th style=\"width:36%\">Signature</th><th>Description</th></tr></thead>";
      const tbody = document.createElement("tbody");

      matched.forEach(function (fn) {
        const tr = document.createElement("tr");
        const tdSig = document.createElement("td");
        const code = document.createElement("code");
        code.className = "fn-sig";
        code.textContent = fn.signature;
        tdSig.appendChild(code);

        const tdDoc = document.createElement("td");
        tdDoc.textContent = fn.doc;

        tr.appendChild(tdSig);
        tr.appendChild(tdDoc);
        tbody.appendChild(tr);
      });

      table.appendChild(tbody);
      tableWrap.appendChild(table);
      block.appendChild(tableWrap);
      stdlibContainer.appendChild(block);
    });

    stdlibSummary.textContent =
      visibleFnCount + " functions across " + visibleGroupCount + " sections";

    if (visibleFnCount === 0) {
      const empty = document.createElement("p");
      empty.textContent = "No standard library functions matched \"" + filterText + "\".";
      stdlibContainer.appendChild(empty);
    }
  }

  stdlibFilter.addEventListener("input", function () {
    filterText = stdlibFilter.value;
    renderStdlib();
  });

  renderTabs();
  renderStdlib();

  // Global search across guide sections + stdlib API
  const guideItems = Array.from(document.querySelectorAll("section.doc-section")).map(function (sec) {
    const h2 = sec.querySelector("h2, h1");
    const firstP = sec.querySelector("p.lead, p");
    return {
      id: sec.id,
      title: h2 ? h2.textContent.trim() : sec.id,
      text: (sec.textContent || "").toLowerCase(),
      snippet: firstP ? firstP.textContent.trim().slice(0, 160) : "",
    };
  });

  function runGlobalSearch() {
    const q = globalSearch.value.trim().toLowerCase();
    if (!q) {
      searchPanel.hidden = true;
      searchList.innerHTML = "";
      return;
    }

    const matches = [];
    guideItems.forEach(function (g) {
      if (g.title.toLowerCase().includes(q) || g.text.includes(q)) {
        matches.push({
          href: "#" + g.id,
          title: g.title + " (Guide)",
          snippet: g.snippet,
          nsKey: null,
        });
      }
    });

    allEntries.forEach(function (fn) {
      if (
        fn.fullPath.toLowerCase().includes(q) ||
        fn.signature.toLowerCase().includes(q) ||
        fn.doc.toLowerCase().includes(q)
      ) {
        matches.push({
          href: "#stdlib-reference",
          title: fn.signature,
          snippet: fn.doc,
          nsKey: fn.groupKey,
        });
      }
    });

    searchTitle.textContent = "Search Results (" + matches.length + ")";
    searchList.innerHTML = "";

    if (matches.length === 0) {
      const li = document.createElement("li");
      li.textContent = "No matching sections or standard library functions.";
      searchList.appendChild(li);
    } else {
      matches.slice(0, 24).forEach(function (m) {
        const li = document.createElement("li");
        const a = document.createElement("a");
        a.className = "search-result-title";
        a.href = m.href;
        a.textContent = m.title;
        a.addEventListener("click", function () {
          if (m.nsKey) {
            activeTab = m.nsKey;
            filterText = "";
            stdlibFilter.value = "";
            renderTabs();
            renderStdlib();
          }
          searchPanel.hidden = true;
        });
        const sn = document.createElement("div");
        sn.className = "search-result-snippet";
        sn.textContent = m.snippet;
        li.appendChild(a);
        li.appendChild(sn);
        searchList.appendChild(li);
      });
    }
    searchPanel.hidden = false;
  }

  globalSearch.addEventListener("input", runGlobalSearch);
  clearSearchBtn.addEventListener("click", function () {
    globalSearch.value = "";
    runGlobalSearch();
  });

  document.addEventListener("keydown", function (e) {
    if (e.key === "/" && document.activeElement !== globalSearch && document.activeElement !== stdlibFilter) {
      e.preventDefault();
      globalSearch.focus();
    } else if (e.key === "Escape" && !searchPanel.hidden) {
      globalSearch.value = "";
      runGlobalSearch();
    }
  });

  // Scroll-spy for left nav and right TOC
  const navLinks = Array.from(document.querySelectorAll(".nav-link"));
  const tocLinks = Array.from(document.querySelectorAll(".toc-link"));
  const sections = Array.from(document.querySelectorAll("section.doc-section"));

  function updateActiveSection() {
    const threshold = 110;
    let currentId = sections[0] ? sections[0].id : "";
    for (let i = 0; i < sections.length; i += 1) {
      const rect = sections[i].getBoundingClientRect();
      if (rect.top <= threshold) {
        currentId = sections[i].id;
      }
    }
    navLinks.forEach(function (a) {
      a.classList.toggle("active", a.getAttribute("href") === "#" + currentId);
    });
    tocLinks.forEach(function (a) {
      a.classList.toggle("active", a.getAttribute("href") === "#" + currentId);
    });
  }

  window.addEventListener("scroll", updateActiveSection, { passive: true });
  updateActiveSection();
})();
