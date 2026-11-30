# ExDoc tabsets

Documented at <https://ex-doc.hexdocs.pm/readme.html#tabsets>. ExDoc's page
script turns the content between `tabs-open` and `tabs-close` into tabs. Each H3
starts a tab and its text is the tab label.

## Hello world

<!-- tabs-open -->
### Elixir
```elixir
IO.puts "Hello, world!"
```
### Erlang
```erlang
io:fwrite("Hello, world!\n").
```
<!-- tabs-close -->

## Another tabset

The tab labels repeat those of the first tabset.

<!-- tabs-open -->

### Elixir

```elixir
Enum.map([1, 2, 3], &(&1 * 2))
```

### Erlang

```erlang
lists:map(fun(X) -> X * 2 end, [1, 2, 3]).
```

<!-- tabs-close -->
