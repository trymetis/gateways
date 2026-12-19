#[cfg(feature = "metrics")]
mod enabled {
    use std::sync::OnceLock;

    use opentelemetry::KeyValue;
    use opentelemetry::metrics::{Counter, Histogram};

    struct Instruments {
        requests: Counter<u64>,
        duration: Histogram<f64>,
        notifications: Counter<u64>,
        arrivals: Counter<u64>,
        sign_in_failures: Counter<u64>,
    }

    fn instruments() -> &'static Instruments {
        static INSTRUMENTS: OnceLock<Instruments> = OnceLock::new();
        INSTRUMENTS.get_or_init(|| {
            let meter = opentelemetry::global::meter("metis-gateway");
            Instruments {
                requests: meter.u64_counter("http.server.requests").build(),
                duration: meter
                    .f64_histogram("http.server.request.duration")
                    .with_unit("s")
                    .build(),
                notifications: meter.u64_counter("metis.gateway.notifications").build(),
                arrivals: meter.u64_counter("metis.gateway.mail.arrivals").build(),
                sign_in_failures: meter.u64_counter("metis.gateway.sign_in.failures").build(),
            }
        })
    }

    pub fn request(route: &str, status: u16, seconds: f64) {
        let attributes = [
            KeyValue::new("http.route", route.to_owned()),
            KeyValue::new("http.response.status_code", i64::from(status)),
        ];
        instruments().requests.add(1, &attributes);
        instruments().duration.record(seconds, &attributes);
    }

    pub fn notification(outcome: &'static str) {
        instruments()
            .notifications
            .add(1, &[KeyValue::new("outcome", outcome)]);
    }

    pub fn arrival(outcome: &'static str) {
        instruments()
            .arrivals
            .add(1, &[KeyValue::new("outcome", outcome)]);
    }

    pub fn sign_in_failure() {
        instruments().sign_in_failures.add(1, &[]);
    }
}

#[cfg(feature = "metrics")]
pub use enabled::{arrival, notification, request, sign_in_failure};

#[cfg(not(feature = "metrics"))]
pub const fn notification(_outcome: &'static str) {}

#[cfg(not(feature = "metrics"))]
pub const fn arrival(_outcome: &'static str) {}

#[cfg(not(feature = "metrics"))]
pub const fn sign_in_failure() {}
