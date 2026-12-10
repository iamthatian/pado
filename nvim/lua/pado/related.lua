local config = require("pado.config")
local project = require("pado.project")

local M = {}

---@param list string[]
---@param seen table<string, boolean>
---@param path string
local function add_candidate(list, seen, path)
  local norm = vim.fs.normalize(path)
  if not seen[norm] then
    seen[norm] = true
    list[#list + 1] = norm
  end
end

---Compute candidate related/alternate file paths (implementation <-> test, header <-> source).
---@param filepath string
---@param root string
---@return string[]
function M.candidates(filepath, root)
  local norm_file = vim.fs.normalize(vim.uv.fs_realpath(filepath) or filepath)
  local norm_root = vim.fs.normalize(vim.uv.fs_realpath(root) or root)
  local prefix = norm_root:sub(-1) == "/" and norm_root or (norm_root .. "/")
  local rel = norm_file:sub(1, #prefix) == prefix and norm_file:sub(#prefix + 1) or vim.fs.basename(norm_file)

  local out = {}
  local seen = { [norm_file] = true }

  -- 1. User custom rules first
  for _, rule in ipairs(config.get().related.custom_rules or {}) do
    if rel:match(rule.pattern) then
      local targets = type(rule.target) == "table" and rule.target or { rule.target }
      for _, tmpl in ipairs(targets) do
        local replaced = rel:gsub(rule.pattern, tmpl)
        add_candidate(out, seen, vim.fs.joinpath(norm_root, replaced))
      end
    end
  end

  local dir = vim.fs.dirname(norm_file)
  local filename = vim.fs.basename(norm_file)
  local stem, ext = filename:match("^(.+)%.([^%.]+)$")
  if not stem or not ext then
    return out
  end

  -- 2. Go: foo.go <-> foo_test.go
  if ext == "go" then
    if stem:match("_test$") then
      add_candidate(out, seen, vim.fs.joinpath(dir, stem:gsub("_test$", "") .. ".go"))
    else
      add_candidate(out, seen, vim.fs.joinpath(dir, stem .. "_test.go"))
    end
  end

  -- 3. Rust: src/foo.rs <-> tests/foo_tests.rs, tests/foo_test.rs, tests/foo.rs (including workspace crates)
  if ext == "rs" then
    local crate_prefix, inner = rel:match("^(.-)src/(.+)%.rs$")
    if inner then
      local base = vim.fs.basename(inner)
      add_candidate(out, seen, vim.fs.joinpath(norm_root, crate_prefix .. "tests/" .. base .. "_tests.rs"))
      add_candidate(out, seen, vim.fs.joinpath(norm_root, crate_prefix .. "tests/" .. base .. "_test.rs"))
      add_candidate(out, seen, vim.fs.joinpath(norm_root, crate_prefix .. "tests/" .. base .. ".rs"))
    end
    local test_crate, test_name = rel:match("^(.-)tests/(.+)%.rs$")
    if test_name then
      local stripped = test_name:gsub("_tests$", ""):gsub("_test$", "")
      add_candidate(out, seen, vim.fs.joinpath(norm_root, test_crate .. "src/" .. stripped .. ".rs"))
    end
  end

  -- 4. JS/TS/JSX/TSX: foo.ts <-> foo.test.ts, foo.spec.ts, __tests__/foo.test.ts
  if vim.tbl_contains({ "js", "jsx", "ts", "tsx", "mjs", "cjs" }, ext) then
    if stem:match("%.test$") or stem:match("%.spec$") then
      local base = stem:gsub("%.test$", ""):gsub("%.spec$", "")
      add_candidate(out, seen, vim.fs.joinpath(dir, base .. "." .. ext))
      if vim.fs.basename(dir) == "__tests__" then
        add_candidate(out, seen, vim.fs.joinpath(vim.fs.dirname(dir), base .. "." .. ext))
      end
    else
      add_candidate(out, seen, vim.fs.joinpath(dir, stem .. ".test." .. ext))
      add_candidate(out, seen, vim.fs.joinpath(dir, stem .. ".spec." .. ext))
      add_candidate(out, seen, vim.fs.joinpath(dir, "__tests__", stem .. ".test." .. ext))
      add_candidate(out, seen, vim.fs.joinpath(dir, "__tests__", stem .. ".spec." .. ext))
    end
  end

  -- 5. Python: foo.py <-> test_foo.py, foo_test.py, tests/test_foo.py
  if ext == "py" then
    if stem:match("^test_") or stem:match("_test$") then
      local base = stem:gsub("^test_", ""):gsub("_test$", "")
      add_candidate(out, seen, vim.fs.joinpath(dir, base .. ".py"))
      if rel:match("^tests/") then
        add_candidate(out, seen, vim.fs.joinpath(norm_root, "src", base .. ".py"))
        add_candidate(out, seen, vim.fs.joinpath(norm_root, base .. ".py"))
      end
    else
      add_candidate(out, seen, vim.fs.joinpath(dir, "test_" .. stem .. ".py"))
      add_candidate(out, seen, vim.fs.joinpath(dir, stem .. "_test.py"))
      add_candidate(out, seen, vim.fs.joinpath(norm_root, "tests", "test_" .. stem .. ".py"))
    end
  end

  -- 6. C/C++: source <-> header
  local c_src = { c = true, cc = true, cpp = true, cxx = true, m = true, mm = true }
  local c_hdr = { h = true, hh = true, hpp = true, hxx = true }
  if c_src[ext] then
    for _, hext in ipairs({ "hpp", "h", "hh", "hxx" }) do
      add_candidate(out, seen, vim.fs.joinpath(dir, stem .. "." .. hext))
      if rel:match("^src/") then
        local hdr = rel:gsub("^src/", "include/"):gsub("%." .. ext .. "$", "." .. hext)
        add_candidate(out, seen, vim.fs.joinpath(norm_root, hdr))
      end
    end
  elseif c_hdr[ext] then
    for _, sext in ipairs({ "cpp", "c", "cc", "cxx" }) do
      add_candidate(out, seen, vim.fs.joinpath(dir, stem .. "." .. sext))
      if rel:match("^include/") then
        local src = rel:gsub("^include/", "src/"):gsub("%." .. ext .. "$", "." .. sext)
        add_candidate(out, seen, vim.fs.joinpath(norm_root, src))
      end
    end
  end

  -- 7. Java/Kotlin: src/main/.../Foo.java <-> src/test/.../FooTest.java
  if ext == "java" or ext == "kt" then
    if rel:match("^src/main/") then
      local test_rel = rel:gsub("^src/main/", "src/test/"):gsub("%." .. ext .. "$", "Test." .. ext)
      add_candidate(out, seen, vim.fs.joinpath(norm_root, test_rel))
    elseif rel:match("^src/test/") then
      local main_rel = rel:gsub("^src/test/", "src/main/"):gsub("Test%." .. ext .. "$", "." .. ext)
      add_candidate(out, seen, vim.fs.joinpath(norm_root, main_rel))
    end
  end

  -- 8. Lua: lua/<mod>.lua <-> tests/<mod>_spec.lua, spec/<mod>_spec.lua
  if ext == "lua" then
    if stem:match("_spec$") or stem:match("_test$") then
      local base = stem:gsub("_spec$", ""):gsub("_test$", "")
      local sub = rel:gsub("^tests/", ""):gsub("^spec/", ""):gsub("_spec%.lua$", ".lua"):gsub("_test%.lua$", ".lua")
      add_candidate(out, seen, vim.fs.joinpath(norm_root, "lua", sub))
      add_candidate(out, seen, vim.fs.joinpath(norm_root, "lua", base .. ".lua"))
    else
      local sub = rel:gsub("^lua/", ""):gsub("%.lua$", "")
      add_candidate(out, seen, vim.fs.joinpath(norm_root, "tests", sub .. "_spec.lua"))
      add_candidate(out, seen, vim.fs.joinpath(norm_root, "tests", stem .. "_spec.lua"))
      add_candidate(out, seen, vim.fs.joinpath(norm_root, "spec", sub .. "_spec.lua"))
    end
  end

  -- 9. Swift: Sources/<Pkg>/Foo.swift <-> Tests/<Pkg>Tests/FooTests.swift
  if ext == "swift" then
    local pkg, rest = rel:match("^Sources/([^/]+)/(.+)%.swift$")
    if pkg and rest then
      add_candidate(out, seen, vim.fs.joinpath(norm_root, "Tests", pkg .. "Tests", rest .. "Tests.swift"))
    end
    local tpkg, trest = rel:match("^Tests/([^/]+)Tests/(.+)Tests%.swift$")
    if tpkg and trest then
      add_candidate(out, seen, vim.fs.joinpath(norm_root, "Sources", tpkg, trest .. ".swift"))
    end
  end

  return out
end

---Jump to the related/alternate file for the current buffer.
---@param opts? { split?: "edit"|"split"|"vsplit", buf?: integer }
function M.jump(opts)
  opts = opts or {}
  local buf = opts.buf or vim.api.nvim_get_current_buf()
  local filepath = vim.api.nvim_buf_get_name(buf)
  if filepath == "" then
    vim.notify("pado: current buffer has no file path", vim.log.levels.WARN)
    return
  end

  local root = project.root(buf)
  if not root then
    vim.notify("pado: could not determine project root", vim.log.levels.WARN)
    return
  end

  local all = M.candidates(filepath, root)
  local existing = vim.tbl_filter(function(p)
    return vim.fn.filereadable(p) == 1
  end, all)

  local open_cmd = opts.split or "edit"

  if #existing == 1 then
    vim.cmd(open_cmd .. " " .. vim.fn.fnameescape(existing[1]))
    return
  end

  if #existing > 1 then
    vim.ui.select(existing, {
      prompt = "Related file:",
      format_item = function(p)
        local prefix = root:sub(-1) == "/" and root or (root .. "/")
        return p:sub(1, #prefix) == prefix and p:sub(#prefix + 1) or p
      end,
    }, function(choice)
      if choice then
        vim.cmd(open_cmd .. " " .. vim.fn.fnameescape(choice))
      end
    end)
    return
  end

  vim.notify("pado: no related file found for " .. vim.fs.basename(filepath), vim.log.levels.INFO)
end

return M
