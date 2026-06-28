local cli = require("pado.cli")
local config = require("pado.config")
local picker = require("pado.picker")

local M = {}

function M.check()
  local health = vim.health
  health.start("pado.nvim")

  if vim.fn.has("nvim-0.10") == 1 then
    health.ok("Neovim >= 0.10 (" .. tostring(vim.version()) .. ")")
  else
    health.error("Neovim 0.10+ is required for vim.system and vim.fs.root")
  end

  local bin = cli.pado_bin()
  if bin then
    local ok, out = cli.run_sync({ "--version" }, { bin = bin })
    if ok then
      health.ok("pado CLI found: " .. bin .. " (" .. vim.trim(out) .. ")")
    else
      health.warn("pado CLI found at " .. bin .. " but --version failed")
    end
  else
    health.warn("pado CLI not found on PATH", {
      "Install with `cargo install --path pado` or set `bin = '/path/to/pado'` in setup()",
      "Pure-Lua root detection, buffers, and related files still work without the CLI",
    })
  end

  local fetch_bin = cli.padofetch_bin()
  if fetch_bin then
    health.ok("padofetch found: " .. fetch_bin)
  else
    health.info("padofetch not found (optional; enriches :Pado info)")
  end

  local detected_picker = picker.detect()
  health.ok("Picker backend: " .. detected_picker .. " (configured: " .. config.get().picker .. ")")

  if vim.fn.executable("rg") == 1 then
    health.ok("ripgrep (rg) found")
  else
    health.info("ripgrep (rg) not found (only needed for fallback grep)")
  end

  if bin then
    local ok, out = cli.run_sync({ "doctor" }, { bin = bin })
    if ok then
      health.ok("`pado doctor` passed")
    else
      health.warn("`pado doctor` reported issues:\n" .. vim.trim(out))
    end
  end
end

return M
