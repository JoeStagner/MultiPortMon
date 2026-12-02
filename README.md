# MultiPortMon

A Windows desktop monitor for TCP endpoints, including local SSH, AWS and Kubernetes port forwards.

Install Rust, then run `cargo run --release`. Add endpoints, select the checkboxes for those you want to monitor, set the interval in seconds, and start monitoring. Stop monitoring to edit, add, remove, or change the selection of endpoints. Examples: `localhost:8080`, `127.0.0.1:5432`, `[::1]:8000`, `example.com:443`, and `https://example.com/health`. HTTP and HTTPS URLs use their default ports when no port is specified.

Green means a TCP connection succeeded; red means it failed. This is not ICMP ping or an HTTP health check: URL paths and HTTP response codes are not checked. Error details are shown in the interface. Select at least one external endpoint to enable the comparison: whenever a loopback endpoint fails, all selected non-loopback endpoints are checked immediately and marked as diagnostic checks. These are connectivity comparisons, not automatic mappings to the forwarded service.

Checks run in a background thread. The interval is measured from the beginning of a cycle; if checks take longer than the interval, the next cycle starts after the current one finishes. DNS resolution and multiple connection attempts can delay a cycle. Endpoints, selections, and the interval are saved between application sessions.