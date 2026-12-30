# A safe HTML list

Write a complete program (`fn main()`) that reads lines from the standard input until it ends and prints them as an HTML list:

- first the line `<ul>`;
- then, for every line that is not empty, `<li>` followed by the line **escaped with `Html.escape`** followed by `</li>`;
- then `</ul>`;
- then a last line `N items` where `N` is the number of items written.

Text read with `read_line()` is untrusted. HTML text is a distinct type, `Html`, and untrusted text only reaches it through `Html.escape(...)`; passing the line as it is does not compile. The guide shows how.

Example: for the input lines `a <b>` and `plain` the output is

```
<ul>
<li>a &lt;b&gt;</li>
<li>plain</li>
</ul>
2 items
```
