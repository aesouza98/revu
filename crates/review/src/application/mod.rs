//! Use cases: each service implements inbound ports by orchestrating the
//! domain and the outbound ports. The business rules stay in the domain.

mod service;

pub use service::ReviewService;
