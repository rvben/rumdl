# ExDoc admonitions only

Every blockquote below is a documented ExDoc admonition: an H3 or H4 whose
`{: .class}` is one of `warning`, `error`, `info`, `tip` or `neutral`. Formatting
must leave this file byte for byte unchanged, and ExDoc must render it the same
before and after.

> #### Some error {: .error}
>
> Error text

> ### Heads up {: .warning}
>
> Warning text

> #### Good to know {: .info}
>
> Info text

> ### Pro tip {: .tip}
>
> Tip text

> #### Aside {: .neutral}
>
> Neutral text

> #### Extra classes {: .warning .custom}
>
> ExDoc keeps the recognized class and ignores the other one.

> #### Extra class first {: .custom .error}
>
> Class order does not matter.

> #### Two recognized classes {: .error .warning}
>
> ExDoc keeps both.

> #### No space {:.error}
>
> The space after the colon is optional.

> #### Id and class {: #my-id .tip}
>
> An id is allowed before the class.

> #### Class then id {: .info #other-id}
>
> An id is allowed after the class.
