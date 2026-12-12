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

//! Error issues: every error log carrying the same `error_fingerprint` is one issue.
//!
//! [`fingerprint`] writes `error_fingerprint` onto error records at ingestion. [`scan`] reads
//! new events from each log stream that has the field and keeps one row per fingerprint in
//! `addon_issues`; [`http`] lists the rows and changes their status.

pub use addons_ingest::fingerprint;

pub mod http;
pub mod model;
pub mod notify;
pub mod scan;
pub mod store;
