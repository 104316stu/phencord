//! Wave 3 WIT host import implementation: `host-http`.

#![forbid(unsafe_code)]

use phencord_sdk::types_v2::GrantV2;

use crate::bindings::phencord::plugin::types as wt;
use crate::bindings_v2::phencord::plugin0_2_0::host_http;
use crate::convert::host_error_to_wit;
use crate::convert_v2_wave3::{http_request_from_wit, http_request_to_sec};
use crate::security_v2_http::{validate_http_request, MAX_IN_FLIGHT_HTTP_PER_PLUGIN};
use crate::store_state::PluginStoreState;

impl host_http::Host for PluginStoreState {
    fn is_allowed_http_url(&mut self, url: String) -> bool {
        self.backend.is_allowed_http_url(&url)
    }

    fn http_fetch(&mut self, req: host_http::HttpRequest) -> Result<u64, wt::HostError> {
        self.require_grant_v2(GrantV2::HttpFetch, "host-http::http-fetch")
            .map_err(host_error_to_wit)?;
        let sdk_req = http_request_from_wit(req);
        let sec_req = http_request_to_sec(&sdk_req);
        let custom_rules = self.backend.custom_http_host_rules();
        validate_http_request(&sec_req, &custom_rules).map_err(host_error_to_wit)?;
        let now_ms = self.backend.now_ms();
        if !self.owned_v2.limiters.http_fetch.try_acquire(now_ms) {
            return Err(wt::HostError::LimitExceeded);
        }
        if self.owned_v2.active_http_requests.len() >= MAX_IN_FLIGHT_HTTP_PER_PLUGIN {
            return Err(wt::HostError::LimitExceeded);
        }
        let req_id = self
            .backend
            .http_fetch(&self.plugin_id, &sdk_req)
            .map_err(host_error_to_wit)?;
        self.owned_v2.active_http_requests.insert(req_id);
        Ok(req_id)
    }

    fn cancel_http(&mut self, req_id: u64) -> Result<(), wt::HostError> {
        if !self.owned_v2.active_http_requests.remove(&req_id) {
            return Ok(());
        }
        self.backend
            .cancel_http(&self.plugin_id, req_id)
            .map_err(host_error_to_wit)
    }
}
