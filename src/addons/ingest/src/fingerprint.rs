// This file is part of a fork of OpenObserve and is not part of the upstream project.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

//! Gives every error event a fingerprint at ingestion, so events of the same error can be
//! grouped into one issue. Writes `error_fingerprint`, `error_title` and `error_culprit`
//! onto the record; records that are not errors are left alone.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};
use sha1::{Digest, Sha1};

/// Namespaces of runtimes, frameworks and common libraries. A stack frame under one of
/// them is not application code. The .NET part follows the default exclusions of Sentry's
/// .NET SDK, so an application needs no configuration to be told apart from its libraries.
const LIBRARY_NAMESPACES: &[&str] = &[
    // .NET
    "System",
    "Mono",
    "Microsoft",
    "MS",
    "WinRT",
    "FSharp",
    "Newtonsoft",
    "Serilog",
    "NLog",
    "Npgsql",
    "RabbitMQ",
    "Hangfire",
    "IdentityServer4",
    "IdentityModel",
    "AWSSDK",
    "Amazon",
    "Azure",
    "Polly",
    "Swashbuckle",
    "FluentValidation",
    "Autofac",
    "StackExchange",
    "Dapper",
    "RestSharp",
    "Refit",
    "SkiaSharp",
    "Xamarin",
    "Android",
    "Google",
    "MongoDB",
    "Remotion",
    "AutoMapper",
    "Nest",
    "Elastic",
    "Owin",
    "MediatR",
    "MassTransit",
    "ICSharpCode",
    "Grpc",
    "ServiceStack",
    "OpenTelemetry",
    "Sentry",
    "NATS",
    "Confluent",
    "Quartz",
    "Castle",
    "Scrutor",
    "Humanizer",
    "Oracle",
    "MySql",
    "MySqlConnector",
    "Xunit",
    "NUnit",
    "Moq",
    // JVM
    "java",
    "javax",
    "jakarta",
    "jdk",
    "sun",
    "com.sun",
    "kotlin",
    "kotlinx",
    "scala",
    "org.springframework",
    "org.apache",
    "org.hibernate",
    "org.eclipse",
    "io.netty",
    "reactor",
    "com.fasterxml",
    "org.slf4j",
    "ch.qos",
];

/// Which stack frames belong to the application. A frame is in-app unless its function is
/// under a library namespace ([`LIBRARY_NAMESPACES`] or `exclude`); a namespace in
/// `include` is in-app whatever the other lists say.
#[derive(Clone, Debug, Default)]
pub struct InApp {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

impl InApp {
    /// Only the built-in library list applies.
    pub fn builtin() -> Self {
        Self::default()
    }

    /// The built-in list plus `ZO_ADDONS_IN_APP_INCLUDE` and `ZO_ADDONS_IN_APP_EXCLUDE`,
    /// each a comma-separated list of namespaces. Neither is needed for the usual case.
    fn from_env() -> Self {
        let list = |name: &str| -> Vec<String> {
            std::env::var(name)
                .unwrap_or_default()
                .split(',')
                .map(|v| v.trim().trim_end_matches('.').to_string())
                .filter(|v| !v.is_empty())
                .collect()
        };
        Self {
            include: list("ZO_ADDONS_IN_APP_INCLUDE"),
            exclude: list("ZO_ADDONS_IN_APP_EXCLUDE"),
        }
    }

    fn is_in_app(&self, function: &str) -> bool {
        // A method without a namespace is generated at run time (`lambda_method1545`) and
        // is numbered anew in every process.
        if !function.contains('.') {
            return false;
        }
        if self.include.iter().any(|ns| under(function, ns)) {
            return true;
        }
        !(self.exclude.iter().any(|ns| under(function, ns))
            || LIBRARY_NAMESPACES.iter().any(|ns| under(function, ns)))
    }
}

/// Whether `function` is the namespace itself or something inside it. `Systematic.X` is
/// not under `System`.
fn under(function: &str, namespace: &str) -> bool {
    function
        .strip_prefix(namespace)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

static IN_APP: LazyLock<InApp> = LazyLock::new(InApp::from_env);

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

/// `   at Namespace.Type.Method(args)`, as .NET and the JVM print a frame.
static FRAME: LazyLock<Regex> = LazyLock::new(|| re(r"^\s+at ([^(\s][^(]*)\("));
/// Counters in compiler-generated names (`b__12_0`, `|3_1`) change from build to build.
static GENERATED: LazyLock<Regex> = LazyLock::new(|| re(r"(__|\|)\d+(_\d+)?"));
static ARITY: LazyLock<Regex> = LazyLock::new(|| re(r"`\d+"));
/// The hash in a built file's name: `OrdersView-Dk3x9QaZ.js`.
static ASSET_HASH: LazyLock<Regex> = LazyLock::new(|| re(r"[-.][A-Za-z0-9_-]{8}\.(js|mjs|css)\b"));
static HEX_ID: LazyLock<Regex> = LazyLock::new(|| re(r"\b[0-9a-fA-F]{6,}\b"));
static LONG_NUMBER: LazyLock<Regex> = LazyLock::new(|| re(r"\d{4,}"));
static BROWSER_FRAME: LazyLock<Regex> = LazyLock::new(|| re(r"\n\s+at (\S+) @ "));

/// Ingestion has a path that never builds JSON records. This turns it off, since the
/// fingerprint is computed from them.
pub const READS_JSON_RECORDS: bool = true;

/// Fingerprints the error records of one ingestion batch.
pub fn enrich(records: &mut [(i64, Map<String, Value>)]) {
    for (_, record) in records {
        enrich_record(record, &IN_APP);
    }
}

/// Fingerprints one record if it is an error. A record that already carries an
/// `error_fingerprint` keeps it.
pub fn enrich_record(record: &mut Map<String, Value>, in_app: &InApp) {
    if record.contains_key("error_fingerprint") {
        return;
    }
    let found = if text(record, "type") == "error" && record.contains_key("error_message") {
        browser_error(record)
    // Fork (2026-12-13): the severity alone decides. An exception on a Warning or
    // Information log is one the application handled (a retry, a reconnect).
    } else if matches!(text(record, "severity"), "Error" | "Fatal") {
        backend_error(record, in_app)
    } else {
        return;
    };
    record.insert("error_fingerprint".into(), found.fingerprint.into());
    record.insert("error_title".into(), found.title.into());
    if let Some(culprit) = found.culprit {
        record.insert("error_culprit".into(), culprit.into());
    }
}

struct Found {
    fingerprint: String,
    title: String,
    culprit: Option<String>,
}

fn text<'a>(record: &'a Map<String, Value>, key: &str) -> &'a str {
    record.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn first_line(value: &str) -> &str {
    value.lines().next().unwrap_or_default()
}

fn digest(basis: &str) -> String {
    hex::encode(Sha1::digest(basis.as_bytes()))[..16].to_string()
}

/// A backend log. The application's own stack frames decide; without any, the exception
/// type and the message template do. The rendered message is used only when the log has
/// no template, since it usually carries ids.
fn backend_error(record: &Map<String, Value>, in_app: &InApp) -> Found {
    let ex_type = text(record, "exception_type");
    let template = match text(record, "message_template_text") {
        "" => text(record, "body"),
        template => template,
    };

    let frames: Vec<String> = text(record, "exception_stacktrace")
        .lines()
        .filter_map(|line| FRAME.captures(line))
        .map(|frame| {
            let function = frame[1].trim();
            // The JVM prints the module first: `java.base/java.lang.Thread.run`.
            let function = function.rsplit('/').next().unwrap_or(function);
            let function = GENERATED.replace_all(function, "");
            ARITY.replace_all(&function, "").into_owned()
        })
        .filter(|function| in_app.is_in_app(function))
        .collect();

    let basis = if frames.is_empty() {
        format!("{ex_type}\n{template}")
    } else {
        format!("{ex_type}\n{}", frames.join("\n"))
    };
    Found {
        fingerprint: digest(&basis),
        title: if ex_type.is_empty() {
            first_line(template).to_string()
        } else {
            ex_type.to_string()
        },
        culprit: frames.into_iter().next(),
    }
}

/// A browser error. Its stack is minified and changes with every build, so the error is
/// known by its type and its message with the changing parts removed: asset hashes, long
/// hex ids and long numbers. Short numbers such as an HTTP status are part of the error.
fn browser_error(record: &Map<String, Value>) -> Found {
    let ex_type = match text(record, "error_type") {
        "" => "Error",
        ex_type => ex_type,
    };
    let message = text(record, "error_message");
    let stable = ASSET_HASH.replace_all(message, "-*.$1");
    let stable = HEX_ID.replace_all(&stable, "*");
    let stable = LONG_NUMBER.replace_all(&stable, "*");

    Found {
        fingerprint: digest(&format!("browser\n{ex_type}\n{stable}")),
        title: format!("{ex_type}: {}", first_line(message)),
        culprit: BROWSER_FRAME
            .captures(text(record, "error_stack"))
            .map(|frame| frame[1].to_string()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn run(value: Value) -> Map<String, Value> {
        run_with(value, &InApp::builtin())
    }

    fn run_with(value: Value, in_app: &InApp) -> Map<String, Value> {
        let mut record = value.as_object().unwrap().clone();
        enrich_record(&mut record, in_app);
        record
    }

    fn fp(record: &Map<String, Value>) -> String {
        record
            .get("error_fingerprint")
            .and_then(Value::as_str)
            .expect("the record has a fingerprint")
            .to_string()
    }

    fn backend(ex_type: &str, stack: &str, body: &str) -> Value {
        json!({
            "severity": "Error",
            "exception_type": ex_type,
            "exception_stacktrace": stack,
            "body": body,
            "message_template_text": "Order {OrderId} failed",
        })
    }

    const STACK: &str = "System.InvalidOperationException: boom\n   at Shop.Orders.OrderService.Place(Order order) in /src/Orders/OrderService.cs:line 42\n   at Shop.Api.OrdersController.Post(OrderDto dto) in /src/Api/OrdersController.cs:line 17\n   at Microsoft.AspNetCore.Mvc.Infrastructure.ActionMethodExecutor.Execute(Object controller)\n   at System.Runtime.CompilerServices.TaskAwaiter.GetResult()";

    #[test]
    fn same_error_with_another_message_is_the_same_issue() {
        let a = run(backend(
            "System.InvalidOperationException",
            STACK,
            "Order 1 failed",
        ));
        let b = run(backend(
            "System.InvalidOperationException",
            STACK,
            "Order 2 failed",
        ));
        assert_eq!(fp(&a), fp(&b));
        assert_eq!(fp(&a).len(), 16);
    }

    #[test]
    fn another_exception_type_is_another_issue() {
        let a = run(backend("System.InvalidOperationException", STACK, "x"));
        let b = run(backend("System.ArgumentException", STACK, "x"));
        assert_ne!(fp(&a), fp(&b));
    }

    #[test]
    fn another_code_path_is_another_issue() {
        let other = STACK.replace("OrderService.Place", "OrderService.Cancel");
        let a = run(backend("System.InvalidOperationException", STACK, "x"));
        let b = run(backend("System.InvalidOperationException", &other, "x"));
        assert_ne!(fp(&a), fp(&b));
    }

    #[test]
    fn library_frames_do_not_split_an_issue() {
        // A framework upgrade changes the frames around the application's own.
        let upgraded = STACK
            .replace(
                "Microsoft.AspNetCore.Mvc.Infrastructure.ActionMethodExecutor.Execute(Object controller)",
                "Microsoft.AspNetCore.Mvc.Infrastructure.NewExecutor.Run(Object controller)\n   at Npgsql.NpgsqlCommand.ExecuteReader()\n   at MediatR.Mediator.Send(Object request)",
            );
        let a = run(backend("System.InvalidOperationException", STACK, "x"));
        let b = run(backend("System.InvalidOperationException", &upgraded, "x"));
        assert_eq!(fp(&a), fp(&b));
    }

    #[test]
    fn line_numbers_and_file_paths_do_not_split_an_issue() {
        let moved = STACK
            .replace("line 42", "line 57")
            .replace("/src/", "/build/");
        let a = run(backend("System.InvalidOperationException", STACK, "x"));
        let b = run(backend("System.InvalidOperationException", &moved, "x"));
        assert_eq!(fp(&a), fp(&b));
    }

    #[test]
    fn compiler_generated_counters_do_not_split_an_issue() {
        let one = "   at Shop.Jobs.SyncJob.<Run>b__12_0(Item item)\n   at Shop.Jobs.SyncJob.<Run>g__Load|3_1(Int32 id)\n   at Shop.Data.Repo`1.Get(Guid id)";
        let two = "   at Shop.Jobs.SyncJob.<Run>b__14_2(Item item)\n   at Shop.Jobs.SyncJob.<Run>g__Load|5_0(Int32 id)\n   at Shop.Data.Repo`2.Get(Guid id)";
        let a = run(backend("System.NullReferenceException", one, "x"));
        let b = run(backend("System.NullReferenceException", two, "x"));
        assert_eq!(fp(&a), fp(&b));
    }

    #[test]
    fn the_culprit_is_the_first_application_frame_and_the_title_is_the_type() {
        let stack = "   at System.Linq.Enumerable.First(IEnumerable source)\n   at Shop.Orders.OrderService.Place(Order order)";
        let r = run(backend("System.InvalidOperationException", stack, "x"));
        assert_eq!(r["error_culprit"], "Shop.Orders.OrderService.Place");
        assert_eq!(r["error_title"], "System.InvalidOperationException");
    }

    #[test]
    fn a_namespace_that_only_starts_like_a_library_is_application_code() {
        // "Systematic" is not "System".
        let one = "   at Systematic.Billing.Charge(Card card)";
        let two = "   at Systematic.Billing.Refund(Card card)";
        let a = run(backend("System.Exception", one, "x"));
        let b = run(backend("System.Exception", two, "x"));
        assert_ne!(fp(&a), fp(&b));
        assert_eq!(a["error_culprit"], "Systematic.Billing.Charge");
    }

    #[test]
    fn runtime_generated_methods_do_not_split_an_issue() {
        // Compiled expression trees get a new number in every process.
        let one = "   at Shop.Data.Converter.Decrypt(String v)\n   at lambda_method1545(Closure, QueryContext)\n   at Shop.Jobs.RetryJob.Run()";
        let two = one.replace("lambda_method1545", "lambda_method1756");
        let a = run(backend("System.Exception", one, "x"));
        let b = run(backend("System.Exception", &two, "x"));
        assert_eq!(fp(&a), fp(&b));
    }

    #[test]
    fn without_application_frames_the_type_and_message_template_decide() {
        let lib_only = "   at System.Net.Http.HttpClient.Send()\n   at Microsoft.Extensions.Http.Handler.Send()";
        let mut one = backend(
            "System.Net.Http.HttpRequestException",
            lib_only,
            "Order 1 failed",
        );
        let mut two = backend(
            "System.Net.Http.HttpRequestException",
            lib_only,
            "Order 2 failed",
        );
        let a = run(one.clone());
        let b = run(two.clone());
        assert_eq!(
            fp(&a),
            fp(&b),
            "the rendered message differs, the template does not"
        );

        one["message_template_text"] = json!("Order {OrderId} failed");
        two["message_template_text"] = json!("Payment {PaymentId} failed");
        assert_ne!(fp(&run(one)), fp(&run(two)));
        assert!(a.get("error_culprit").is_none());
    }

    #[test]
    fn an_error_log_without_an_exception_is_grouped_by_its_template() {
        let a = run(
            json!({"severity": "Error", "body": "Sync of store 12 failed", "message_template_text": "Sync of store {StoreId} failed"}),
        );
        let b = run(
            json!({"severity": "Error", "body": "Sync of store 99 failed", "message_template_text": "Sync of store {StoreId} failed"}),
        );
        let c = run(json!({"severity": "Fatal", "body": "Out of disk"}));
        assert_eq!(fp(&a), fp(&b));
        assert_ne!(fp(&a), fp(&c));
        assert_eq!(a["error_title"], "Sync of store {StoreId} failed");
        assert_eq!(c["error_title"], "Out of disk");
    }

    #[test]
    fn a_log_that_is_not_an_error_is_left_alone() {
        let before = json!({"severity": "Information", "body": "Request finished"});
        let after = run(before.clone());
        assert_eq!(Value::Object(after), before);
    }

    // An exception logged below Error is one the application handled: a retried call, a
    // reconnect. It is not an issue, whatever exception fields the log carries.
    #[test]
    fn a_handled_exception_logged_below_error_is_left_alone() {
        for severity in ["Warning", "Information", "Debug"] {
            let before = json!({
                "severity": severity,
                "exception_type": "NATS.Client.Core.NatsException",
                "exception_stacktrace": STACK,
                "body": "Reconnecting",
            });
            let after = run(before.clone());
            assert_eq!(Value::Object(after), before, "{severity}");
        }
    }

    #[test]
    fn an_error_or_fatal_log_is_an_error_with_or_without_an_exception() {
        for severity in ["Error", "Fatal"] {
            let with = run(json!({"severity": severity, "exception_type": "E", "body": "x"}));
            let without = run(json!({"severity": severity, "body": "x"}));
            assert!(with.contains_key("error_fingerprint"), "{severity}");
            assert!(without.contains_key("error_fingerprint"), "{severity}");
        }
    }

    #[test]
    fn a_fingerprint_set_by_the_sender_is_kept() {
        let mut v = backend("System.Exception", STACK, "x");
        v["error_fingerprint"] = json!("mine");
        let r = run(v);
        assert_eq!(r["error_fingerprint"], "mine");
    }

    #[test]
    fn configured_namespaces_override_the_builtin_list() {
        let stack = "   at Microsoft.Contoso.Plugin.Run()\n   at Shop.Legacy.Shim.Call()";
        let custom = InApp {
            include: vec!["Microsoft.Contoso".to_string()],
            exclude: vec!["Shop.Legacy".to_string()],
        };
        let r = run_with(backend("System.Exception", stack, "x"), &custom);
        assert_eq!(r["error_culprit"], "Microsoft.Contoso.Plugin.Run");

        let other = "   at Microsoft.Contoso.Plugin.Run()\n   at Shop.Legacy.Shim.Other()";
        let s = run_with(backend("System.Exception", other, "x"), &custom);
        assert_eq!(fp(&r), fp(&s), "an excluded namespace does not count");
    }

    #[test]
    fn java_frames_are_read_too() {
        let one = "java.lang.IllegalStateException: boom\n\tat com.shop.orders.OrderService.place(OrderService.java:42)\n\tat java.base/java.lang.Thread.run(Thread.java:833)";
        let two = "java.lang.IllegalStateException: boom\n\tat com.shop.orders.OrderService.cancel(OrderService.java:50)\n\tat java.base/java.lang.Thread.run(Thread.java:833)";
        let a = run(backend("java.lang.IllegalStateException", one, "x"));
        let b = run(backend("java.lang.IllegalStateException", two, "x"));
        assert_ne!(fp(&a), fp(&b));
        assert_eq!(a["error_culprit"], "com.shop.orders.OrderService.place");
    }

    fn browser(ex_type: &str, message: &str) -> Value {
        json!({
            "type": "error",
            "error_type": ex_type,
            "error_message": message,
            "error_stack": format!("{ex_type}: {message}\n  at loadOrders @ https://app.example.com/assets/OrdersView-Dk3x9QaZ.js:1:2345\n  at run @ https://app.example.com/assets/index-B_7dZ2pq.js:9:10"),
        })
    }

    #[test]
    fn browser_errors_with_different_http_statuses_are_different_issues() {
        let a = run(browser("AxiosError", "Request failed with status code 500"));
        let b = run(browser("AxiosError", "Request failed with status code 400"));
        assert_ne!(fp(&a), fp(&b));
    }

    #[test]
    fn a_new_build_does_not_split_a_browser_issue() {
        let a = run(browser(
            "TypeError",
            "Failed to fetch dynamically imported module: https://app.example.com/assets/OrdersView-Dk3x9QaZ.js",
        ));
        let b = run(browser(
            "TypeError",
            "Failed to fetch dynamically imported module: https://app.example.com/assets/OrdersView-B_7dZ2pq.js",
        ));
        let c = run(browser(
            "TypeError",
            "Failed to fetch dynamically imported module: https://app.example.com/assets/ProductsView-B_7dZ2pq.js",
        ));
        assert_eq!(fp(&a), fp(&b));
        assert_ne!(fp(&a), fp(&c));
    }

    #[test]
    fn ids_in_a_browser_message_do_not_split_an_issue() {
        assert_eq!(
            fp(&run(browser("Error", "Order 48213 not found"))),
            fp(&run(browser("Error", "Order 51777 not found")))
        );
        assert_eq!(
            fp(&run(browser("Error", "Session 9f8a7c6d5e4b expired"))),
            fp(&run(browser("Error", "Session 0a1b2c3d4e5f expired")))
        );
        assert_ne!(
            fp(&run(browser("Error", "Order 48213 not found"))),
            fp(&run(browser("Error", "Order 48213 was cancelled")))
        );
    }

    #[test]
    fn browser_errors_of_different_types_are_different_issues() {
        let a = run(browser("TypeError", "x is not a function"));
        let b = run(browser("RangeError", "x is not a function"));
        assert_ne!(fp(&a), fp(&b));
    }

    #[test]
    fn a_browser_issue_is_titled_by_type_and_first_message_line() {
        let r = run(browser("TypeError", "x is not a function\nsecond line"));
        assert_eq!(r["error_title"], "TypeError: x is not a function");
        assert_eq!(r["error_culprit"], "loadOrders");
    }

    #[test]
    fn a_backend_error_never_shares_a_fingerprint_with_a_browser_error() {
        let a = run(browser("Error", "Out of disk"));
        let b = run(json!({"severity": "Error", "exception_type": "Error", "body": "Out of disk"}));
        assert_ne!(fp(&a), fp(&b));
    }

    #[test]
    fn a_browser_event_that_is_not_an_error_is_left_alone() {
        let before = json!({"type": "view", "view_url": "https://app.example.com/orders"});
        let after = run(before.clone());
        assert_eq!(Value::Object(after), before);
    }

    #[test]
    fn a_batch_is_fingerprinted_record_by_record() {
        let mut batch = vec![
            (
                1,
                backend("System.Exception", STACK, "x")
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
            (
                2,
                json!({"severity": "Information", "body": "ok"})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        ];
        enrich(&mut batch);
        assert!(batch[0].1.contains_key("error_fingerprint"));
        assert!(!batch[1].1.contains_key("error_fingerprint"));
    }
}
