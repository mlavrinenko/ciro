[doc("Format sources, then run every check")]
fix-check: fmt check

[doc("Run all checks: fast in parallel, then slow")]
check: fast && slow

[doc("Check formatting and workflows in parallel")]
[parallel]
fast: (mmz "rustfmt-check") (mmz "nixfmt-check") (mmz "workflow-check")

[doc("Run lint, coverage and Nix checks in parallel")]
[parallel]
slow: (mmz "lint") (mmz "coverage") (mmz "nix-check")

[doc("Run a recipe under mmz")]
[no-exit-message]
mmz *ARGS:
    mmz --config tools/config/mmz.yaml just {{ ARGS }}

[doc("Show each rule's freshness")]
status:
    mmz --config tools/config/mmz.yaml --status

[doc("Install the tracked pre-commit hook")]
install-hooks:
    bash tools/scripts/check/install-hooks.sh
