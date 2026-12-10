if vim.g.loaded_pado == 1 then
  return
end
vim.g.loaded_pado = 1

vim.api.nvim_create_user_command("Pado", function(opts)
  require("pado.commands").dispatch(opts)
end, {
  nargs = "*",
  bang = true,
  complete = function(arglead, cmdline)
    return require("pado.commands").complete(arglead, cmdline)
  end,
  desc = "Pado project navigator & workflow commands",
})

local plugs = {
  { "<Plug>(PadoSwitch)", function() require("pado").switch() end, "Switch project" },
  { "<Plug>(PadoStarred)", function() require("pado").starred() end, "Switch starred project" },
  { "<Plug>(PadoRecent)", function() require("pado").recent() end, "Switch recent project" },
  { "<Plug>(PadoFiles)", function() require("pado").files() end, "Find project files" },
  { "<Plug>(PadoGrep)", function() require("pado").grep() end, "Grep in project" },
  { "<Plug>(PadoBuffers)", function() require("pado").buffers() end, "Switch project buffers" },
  { "<Plug>(PadoKillBuffers)", function() require("pado").kill_buffers() end, "Kill project buffers" },
  { "<Plug>(PadoRelated)", function() require("pado").related() end, "Jump to related/test file" },
  { "<Plug>(PadoBuild)", function() require("pado").build() end, "Build project" },
  { "<Plug>(PadoTest)", function() require("pado").test() end, "Test project" },
  { "<Plug>(PadoRun)", function() require("pado").run() end, "Run project" },
  { "<Plug>(PadoExec)", function() require("pado").exec() end, "Exec .pado.toml command" },
  { "<Plug>(PadoStar)", function() require("pado").star() end, "Toggle star current project" },
  { "<Plug>(PadoInfo)", function() require("pado").info() end, "Project info" },
}

for _, p in ipairs(plugs) do
  vim.keymap.set("n", p[1], p[2], { silent = true, desc = "Pado: " .. p[3] })
end
