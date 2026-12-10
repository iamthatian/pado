-- Run with:
--   nvim --headless -u NONE -c "set rtp+=nvim" -c "runtime plugin/pado.lua" -l nvim/tests/pado_spec.lua

local passed = 0
local failed = 0

local function test(name, fn)
  local ok, err = pcall(fn)
  if ok then
    passed = passed + 1
    print("  PASS  " .. name)
  else
    failed = failed + 1
    print("  FAIL  " .. name .. "\n        " .. tostring(err))
  end
end

local function assert_eq(actual, expected, msg)
  if actual ~= expected then
    error(string.format("%s: expected %s, got %s", msg or "mismatch", vim.inspect(expected), vim.inspect(actual)))
  end
end

local function assert_true(cond, msg)
  if not cond then
    error(msg or "expected truthy value")
  end
end

-- Isolate pado data store to a temp directory for tests
local tmp_data = vim.fn.tempname()
vim.fn.mkdir(tmp_data, "p")
vim.env.PADO_DATA_DIR = tmp_data

local repo_root = vim.fs.normalize(vim.uv.fs_realpath(vim.uv.cwd()))

print("Running pado.nvim tests (repo=" .. repo_root .. ")...")

local pado = require("pado")
local cli = require("pado.cli")
local project = require("pado.project")
local related = require("pado.related")
local buffers = require("pado.buffers")
local commands = require("pado.commands")
local picker = require("pado.picker")

pado.setup({
  auto_track = false,
  notify = false,
  on_switch = "none",
})

test("CLI binary resolves (PATH or repo target/)", function()
  local bin = cli.pado_bin()
  assert_true(bin ~= nil and vim.fn.executable(bin) == 1, "pado binary should resolve")
end)

test("Project root detection from nested file", function()
  local nested = vim.fs.joinpath(repo_root, "libpado", "src", "project.rs")
  local root = pado.root(nested, { workspace = true })
  assert_eq(root, repo_root, "workspace root")
end)

test("Reads .pado.toml [commands]", function()
  local cmds = project.read_pado_toml(repo_root)
  assert_eq(cmds.build, "cargo build --release", "build command")
  assert_eq(cmds.test, "cargo test --all-features", "test command")
  assert_eq(cmds.check, "cargo check && cargo clippy", "check command")
end)

test("Command completion for subcommands and .pado.toml exec", function()
  local subs = commands.complete("sw", "Pado sw")
  assert_true(vim.tbl_contains(subs, "switch"), "should complete switch")

  vim.cmd("edit " .. vim.fn.fnameescape(vim.fs.joinpath(repo_root, "Cargo.toml")))
  local exec_cmds = commands.complete("c", "Pado exec c")
  assert_true(vim.tbl_contains(exec_cmds, "check"), "should complete check from .pado.toml")
end)

test("Related file detection (Rust, Go, TS, Python, C++, Lua)", function()
  -- Rust workspace crate in this actual repo
  local rs_src = vim.fs.joinpath(repo_root, "libpado", "src", "project.rs")
  local rs_cands = related.candidates(rs_src, repo_root)
  local expected_rs_test = vim.fs.normalize(vim.fs.joinpath(repo_root, "libpado", "tests", "project_tests.rs"))
  assert_true(vim.tbl_contains(rs_cands, expected_rs_test), "Rust impl -> test")

  local rs_back = related.candidates(expected_rs_test, repo_root)
  assert_true(vim.tbl_contains(rs_back, vim.fs.normalize(rs_src)), "Rust test -> impl")

  -- Go
  local go_cands = related.candidates("/tmp/app/server.go", "/tmp/app")
  assert_true(vim.tbl_contains(go_cands, "/tmp/app/server_test.go"), "Go impl -> test")

  -- TS
  local ts_cands = related.candidates("/tmp/web/src/Button.tsx", "/tmp/web")
  assert_true(vim.tbl_contains(ts_cands, "/tmp/web/src/Button.test.tsx"), "TSX impl -> test")

  -- C++
  local cpp_cands = related.candidates("/tmp/cpp/src/engine.cpp", "/tmp/cpp")
  assert_true(vim.tbl_contains(cpp_cands, "/tmp/cpp/include/engine.hpp"), "C++ src -> include header")

  -- Lua
  local lua_cands = related.candidates(vim.fs.joinpath(repo_root, "nvim", "lua", "pado", "init.lua"), vim.fs.joinpath(repo_root, "nvim"))
  assert_true(
    vim.tbl_contains(lua_cands, vim.fs.normalize(vim.fs.joinpath(repo_root, "nvim", "tests", "init_spec.lua"))),
    "Lua -> spec"
  )
end)

test("Related file jump actually opens libpado/tests/project_tests.rs", function()
  vim.cmd("edit " .. vim.fn.fnameescape(vim.fs.joinpath(repo_root, "libpado", "src", "project.rs")))
  pado.related()
  local cur = vim.fs.normalize(vim.uv.fs_realpath(vim.api.nvim_buf_get_name(0)))
  local expected = vim.fs.normalize(vim.fs.joinpath(repo_root, "libpado", "tests", "project_tests.rs"))
  assert_eq(cur, expected, "should jump to project_tests.rs")
end)

test("Project-scoped buffers list and kill", function()
  local f1 = vim.fs.joinpath(repo_root, "README.md")
  local f2 = vim.fs.joinpath(repo_root, "Cargo.toml")
  vim.cmd("edit " .. vim.fn.fnameescape(f1))
  vim.cmd("edit " .. vim.fn.fnameescape(f2))

  local list = buffers.list(repo_root)
  assert_true(#list >= 2, "should list at least 2 project buffers")

  local closed = buffers.kill(repo_root)
  assert_true(closed >= 2, "should close project buffers")
end)

test("CLI add, list, star, and switch_to with User PadoProjectSwitched", function()
  local done = false
  local listed = nil
  local switched_event = nil

  vim.api.nvim_create_autocmd("User", {
    pattern = "PadoProjectSwitched",
    once = true,
    callback = function(ev)
      switched_event = ev.data
    end,
  })

  cli.add(repo_root, function(ok)
    assert_true(ok, "cli.add should succeed")
    cli.star(repo_root, false, function(star_ok)
      assert_true(star_ok, "cli.star should succeed")
      cli.list({ starred = true }, function(projects, err)
        assert_true(err == nil, "cli.list err: " .. tostring(err))
        listed = projects
        done = true
      end)
    end)
  end)

  vim.wait(5000, function()
    return done
  end, 20)

  assert_true(done, "async CLI chain timed out")
  assert_eq(#listed, 1, "should have 1 starred project")
  assert_eq(listed[1].name, "pado", "project name")
  assert_true(listed[1].starred, "project should be starred")

  project.switch_to(listed[1], { on_switch = "none" })
  assert_true(switched_event ~= nil and switched_event.name == "pado", "PadoProjectSwitched fired")
  assert_true(pado.statusline():find("pado", 1, true) ~= nil, "statusline includes project name")
end)

test("Picker detection returns valid backend", function()
  local b = picker.detect()
  assert_true(type(b) == "string" and b ~= "", "picker backend detected: " .. tostring(b))
end)

vim.fn.delete(tmp_data, "rf")

print(string.format("\nResults: %d passed, %d failed", passed, failed))
if failed > 0 then
  vim.cmd("cquit 1")
end
