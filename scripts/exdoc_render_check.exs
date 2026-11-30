#!/usr/bin/env elixir
# Shows how ExDoc renders a Markdown file before and after `rumdl fmt`, with
# MD001's `exdoc-headings` setting off (default) and on (exdoc).
#
# Usage, with Elixir and Erlang already installed:
#
#     elixir scripts/exdoc_render_check.exs [options] FIXTURE.md [FIXTURE.md ...]
#
# Usage through mise, which installs the pinned versions only for this command
# (the `-otp-N` suffix on elixir must match the erlang major version):
#
#     mise exec elixir@1.20.5-otp-29 erlang@29 -- \
#       elixir scripts/exdoc_render_check.exs [options] FIXTURE.md [FIXTURE.md ...]
#
# For example, against a debug build and every ExDoc fixture:
#
#     cargo build
#     mise exec elixir@1.20.5-otp-29 erlang@29 -- \
#       elixir scripts/exdoc_render_check.exs --rumdl target/debug/rumdl \
#       tests/fixtures/exdoc/*.md
#
# scripts/exdoc_render_check.sh wraps all of this: it builds rumdl, picks mise or
# plain elixir, defaults to every fixture in tests/fixtures/exdoc, and can remove
# what mise installed for the run.
#
# Options:
#
#     --rumdl PATH     rumdl binary to run (default: `rumdl` on PATH, or $RUMDL)
#     --mode MODE      default, exdoc or both (default: both). `exdoc` runs rumdl
#                      with `--config MD001.exdoc-headings=true`.
#     --enable RULES   comma-separated rules to enable (default: MD001)
#     --all-rules      run rumdl with its default rule set instead of --enable
#     --html           print the full rendered HTML instead of only the changed lines
#
# Each fixture is piped to `rumdl fmt --isolated -` and both versions are rendered
# in memory with ExDoc's own Markdown processor (Earmark). Nothing is written to
# disk and no ExDoc project or site is generated. The report shows the Markdown
# diff, then the rendered HTML for the lines that differ.
#
# ExDoc turns a blockquote into an admonition only when its first child is an
# H3 or H4 whose `{: .class}` is one of: warning, error, info, tip, neutral. The
# rendered HTML shows this as `<section class="admonition error" role="note">`.
# A plain blockquote renders as `<blockquote>`.
#
# ExDoc builds tabs in the browser. Its page script starts a tab at each `<h3>`
# between the `tabs-open` and `tabs-close` comments, which are present in the
# HTML printed here, so a lost tab shows up as an `<h3>` that became an `<h2>`.
#
# Exit status is 0 when every fixture renders identically before and after
# formatting in every selected mode, 1 when any differs, and 2 on a usage or
# tooling error. A difference is expected in default mode for the admonition and
# tab fixtures, and for fixtures that contain ordinary blockquote headings that
# rumdl is supposed to fix; read the report to see which lines changed.

Mix.install([{:ex_doc, ">= 0.34.0"}])

defmodule ExdocRenderCheck do
  @moduledoc false

  @modes %{
    "default" => [:default],
    "exdoc" => [:exdoc],
    "both" => [:default, :exdoc]
  }

  def main(argv) do
    {opts, files} =
      OptionParser.parse!(argv,
        strict: [
          rumdl: :string,
          mode: :string,
          enable: :string,
          all_rules: :boolean,
          html: :boolean
        ]
      )

    if files == [], do: usage_error("no fixture files given")

    modes =
      Map.get(@modes, opts[:mode] || "both") ||
        usage_error("--mode must be one of: #{@modes |> Map.keys() |> Enum.sort() |> Enum.join(", ")}")

    rumdl = opts[:rumdl] || System.get_env("RUMDL") || "rumdl"
    # System.cmd/3 resolves bare names on PATH but needs an absolute path otherwise.
    rumdl = if String.contains?(rumdl, "/"), do: Path.expand(rumdl), else: rumdl

    rule_args =
      if opts[:all_rules], do: [], else: ["--enable", opts[:enable] || "MD001"]

    settings = %{rumdl: rumdl, rule_args: rule_args, full_html?: opts[:html] || false}

    results = Enum.map(files, &check(&1, modes, settings))
    System.halt(if Enum.all?(results, & &1), do: 0, else: 1)
  end

  defp check(path, modes, settings) do
    before_md = File.read!(path)
    before_html = render(before_md)

    IO.puts(["\n", String.duplicate("=", 78), "\n", path, "\n", String.duplicate("=", 78)])

    results =
      Enum.map(modes, fn mode ->
        after_md = format(before_md, mode, settings)
        after_html = render(after_md)

        IO.puts(["\n##### mode: ", Atom.to_string(mode), " #####"])
        section("Markdown changed by rumdl", diff(before_md, after_md))

        cond do
          settings.full_html? ->
            section("Rendered before", before_html)
            section("Rendered after", after_html)

          before_html == after_html ->
            :ok

          true ->
            section("Rendered HTML, lines that differ", diff(before_html, after_html))
        end

        same? = before_html == after_html
        IO.puts(if same?, do: "\nRESULT: renders identically", else: "\nRESULT: rendering changed")
        same?
      end)

    Enum.all?(results)
  end

  # Pipes the document through `rumdl fmt` on stdin and returns stdout. System.cmd/3
  # has no stdin option, so the shell feeds it from an environment variable.
  defp format(markdown, mode, %{rumdl: rumdl, rule_args: rule_args}) do
    mode_args = if mode == :exdoc, do: ["--config", "MD001.exdoc-headings=true"], else: []
    args = ["fmt", "--isolated", "--no-cache"] ++ rule_args ++ mode_args ++ ["-"]

    # `fmt` exits 1 when issues remain after fixing; both 0 and 1 mean it ran.
    # Its diagnostics go to stderr and are dropped unless it failed.
    case pipe(markdown, rumdl, args, "2>/dev/null") do
      {out, status} when status in [0, 1] ->
        out

      _ ->
        {out, status} = pipe(markdown, rumdl, args, "2>&1")
        usage_error("rumdl exited #{status}:\n#{out}")
    end
  end

  defp pipe(markdown, program, args, stderr_redirect) do
    System.cmd("sh", ["-c", ~s(printf '%s' "$EXDOC_INPUT" | "$@" #{stderr_redirect}), "sh", program | args],
      env: [{"EXDOC_INPUT", markdown}]
    )
  end

  # ExDoc's HTML AST, serialised one top-level node per line so diffs are readable.
  defp render(markdown) do
    markdown
    |> ExDoc.DocAST.parse!("text/markdown", markdown_processor: ExDoc.Markdown.Earmark)
    |> Enum.map_join("\n", &ExDoc.DocAST.to_html/1)
  end

  defp diff(a, b) do
    a_lines = String.split(a, "\n")
    b_lines = String.split(b, "\n")

    case List.myers_difference(a_lines, b_lines) do
      [{:eq, _}] ->
        "(no differences)"

      ops ->
        ops
        |> Enum.flat_map(fn
          {:eq, _} -> []
          {:del, lines} -> Enum.map(lines, &("- " <> &1))
          {:ins, lines} -> Enum.map(lines, &("+ " <> &1))
        end)
        |> Enum.join("\n")
    end
  end

  defp section(title, body), do: IO.puts(["\n--- ", title, " ---\n", body])

  defp usage_error(message) do
    IO.puts(:stderr, "exdoc_render_check: #{message}")
    System.halt(2)
  end
end

ExdocRenderCheck.main(System.argv())
