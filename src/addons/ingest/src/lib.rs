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

//! The part of the fork's additions that runs inside ingestion.
//!
//! The ingestion code of `openobserve-core` calls into this crate, so it depends on nothing of
//! OpenObserve. The features built on what it writes live in the `addons` crate, which sits above
//! `openobserve-core` and can use its services.

pub mod fingerprint;
