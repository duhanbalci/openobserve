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

//! The `addon_issues`, `addon_issue_scans`, `addon_issue_notify_settings` and
//! `addon_issue_notifications` tables.
//!
//! The tables are created here on every start and are not part of the upstream migration
//! list, so upstream schema versions never have to be renumbered around them.

use infra::{db::get_orm_client_rw, dist_lock};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Schema, Set,
    sea_query::{Index, OnConflict},
};

use super::{
    model::{Issue, Status},
    notify::{Event, Pending, Settings},
};

pub mod issues {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "addon_issues")]
    pub struct Model {
        #[sea_orm(
            primary_key,
            auto_increment = false,
            column_type = "String(StringLen::N(64))"
        )]
        pub id: String,
        #[sea_orm(column_type = "String(StringLen::N(256))")]
        pub org_id: String,
        #[sea_orm(column_type = "String(StringLen::N(256))")]
        pub stream_name: String,
        #[sea_orm(column_type = "String(StringLen::N(128))")]
        pub fingerprint: String,
        #[sea_orm(column_type = "Text")]
        pub title: String,
        #[sea_orm(column_type = "Text")]
        pub culprit: String,
        #[sea_orm(column_type = "String(StringLen::N(16))")]
        pub status: String,
        pub first_seen: i64,
        pub last_seen: i64,
        pub event_count: i64,
        pub resolved_at: Option<i64>,
        #[sea_orm(column_type = "String(StringLen::N(256))", nullable)]
        pub resolved_by: Option<String>,
        pub regressed_at: Option<i64>,
        pub created_at: i64,
        pub updated_at: i64,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod scans {
    use sea_orm::entity::prelude::*;

    /// How far each stream has been scanned.
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "addon_issue_scans")]
    pub struct Model {
        #[sea_orm(
            primary_key,
            auto_increment = false,
            column_type = "String(StringLen::N(256))"
        )]
        pub org_id: String,
        #[sea_orm(
            primary_key,
            auto_increment = false,
            column_type = "String(StringLen::N(256))"
        )]
        pub stream_name: String,
        pub scanned_until: i64,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod notify_settings {
    use sea_orm::entity::prelude::*;

    /// Who an organization tells about its issues.
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "addon_issue_notify_settings")]
    pub struct Model {
        #[sea_orm(
            primary_key,
            auto_increment = false,
            column_type = "String(StringLen::N(256))"
        )]
        pub org_id: String,
        /// The whole settings object as JSON, so a new option needs no new column.
        #[sea_orm(column_type = "Text")]
        pub settings: String,
        pub updated_at: i64,
        #[sea_orm(column_type = "String(StringLen::N(256))")]
        pub updated_by: String,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod notifications {
    use sea_orm::entity::prelude::*;

    /// Messages waiting to be delivered.
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "addon_issue_notifications")]
    pub struct Model {
        #[sea_orm(
            primary_key,
            auto_increment = false,
            column_type = "String(StringLen::N(64))"
        )]
        pub id: String,
        #[sea_orm(column_type = "String(StringLen::N(256))")]
        pub org_id: String,
        #[sea_orm(column_type = "String(StringLen::N(256))")]
        pub stream_name: String,
        #[sea_orm(column_type = "String(StringLen::N(64))", nullable)]
        pub issue_id: Option<String>,
        #[sea_orm(column_type = "String(StringLen::N(16))")]
        pub event: String,
        pub omitted: i64,
        /// JSON list of the destination names still to send to.
        #[sea_orm(column_type = "Text")]
        pub destinations: String,
        pub attempts: i32,
        pub next_attempt_at: i64,
        pub created_at: i64,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// Creates the tables and indexes if they are missing.
///
/// Uses the read-write client: the upstream DDL pool is already closed when addons start.
pub async fn init_tables() -> anyhow::Result<()> {
    let locker = dist_lock::lock("/addons/issues/ddl", 0).await?;
    let result = create_tables().await;
    dist_lock::unlock(&locker).await?;
    result
}

async fn create_tables() -> anyhow::Result<()> {
    let client = get_orm_client_rw().await;
    let backend = client.get_database_backend();
    let schema = Schema::new(backend);

    let table = schema
        .create_table_from_entity(issues::Entity)
        .if_not_exists()
        .take();
    client.execute(backend.build(&table)).await?;
    let table = schema
        .create_table_from_entity(scans::Entity)
        .if_not_exists()
        .take();
    client.execute(backend.build(&table)).await?;

    let table = schema
        .create_table_from_entity(notify_settings::Entity)
        .if_not_exists()
        .take();
    client.execute(backend.build(&table)).await?;
    let table = schema
        .create_table_from_entity(notifications::Entity)
        .if_not_exists()
        .take();
    client.execute(backend.build(&table)).await?;
    let by_due = Index::create()
        .if_not_exists()
        .name("addon_issue_notifications_due_idx")
        .table(notifications::Entity)
        .col(notifications::Column::NextAttemptAt)
        .take();
    client.execute(backend.build(&by_due)).await?;

    let by_fingerprint = Index::create()
        .if_not_exists()
        .name("addon_issues_fingerprint_idx")
        .table(issues::Entity)
        .col(issues::Column::OrgId)
        .col(issues::Column::StreamName)
        .col(issues::Column::Fingerprint)
        .unique()
        .take();
    client.execute(backend.build(&by_fingerprint)).await?;
    let by_last_seen = Index::create()
        .if_not_exists()
        .name("addon_issues_last_seen_idx")
        .table(issues::Entity)
        .col(issues::Column::OrgId)
        .col(issues::Column::LastSeen)
        .take();
    client.execute(backend.build(&by_last_seen)).await?;
    Ok(())
}

fn to_issue(row: issues::Model) -> Issue {
    Issue {
        id: row.id,
        org_id: row.org_id,
        stream_name: row.stream_name,
        fingerprint: row.fingerprint,
        title: row.title,
        culprit: row.culprit,
        // A status this build does not know is shown as open, never hidden.
        status: Status::parse(&row.status).unwrap_or(Status::Unresolved),
        first_seen: row.first_seen,
        last_seen: row.last_seen,
        event_count: row.event_count,
        resolved_at: row.resolved_at,
        resolved_by: row.resolved_by,
        regressed_at: row.regressed_at,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

fn to_row(issue: &Issue) -> issues::ActiveModel {
    issues::ActiveModel {
        id: Set(issue.id.clone()),
        org_id: Set(issue.org_id.clone()),
        stream_name: Set(issue.stream_name.clone()),
        fingerprint: Set(issue.fingerprint.clone()),
        title: Set(issue.title.clone()),
        culprit: Set(issue.culprit.clone()),
        status: Set(issue.status.as_str().to_string()),
        first_seen: Set(issue.first_seen),
        last_seen: Set(issue.last_seen),
        event_count: Set(issue.event_count),
        resolved_at: Set(issue.resolved_at),
        resolved_by: Set(issue.resolved_by.clone()),
        regressed_at: Set(issue.regressed_at),
        created_at: Set(issue.created_at),
        updated_at: Set(issue.updated_at),
    }
}

pub async fn find_by_fingerprints(
    org_id: &str,
    stream_name: &str,
    fingerprints: &[String],
) -> anyhow::Result<Vec<Issue>> {
    let mut found = Vec::new();
    // Chunked to stay under the bind-parameter limits of both backends.
    for chunk in fingerprints.chunks(500) {
        let rows = issues::Entity::find()
            .filter(issues::Column::OrgId.eq(org_id))
            .filter(issues::Column::StreamName.eq(stream_name))
            .filter(issues::Column::Fingerprint.is_in(chunk.iter().cloned()))
            .all(get_orm_client_rw().await)
            .await?;
        found.extend(rows.into_iter().map(to_issue));
    }
    Ok(found)
}

pub async fn insert(issue: &Issue) -> anyhow::Result<()> {
    to_row(issue).insert(get_orm_client_rw().await).await?;
    Ok(())
}

pub async fn update(issue: &Issue) -> anyhow::Result<()> {
    to_row(issue).update(get_orm_client_rw().await).await?;
    Ok(())
}

pub async fn get(org_id: &str, id: &str) -> anyhow::Result<Option<Issue>> {
    let row = issues::Entity::find_by_id(id)
        .filter(issues::Column::OrgId.eq(org_id))
        .one(get_orm_client_rw().await)
        .await?;
    Ok(row.map(to_issue))
}

pub struct ListFilter<'a> {
    pub org_id: &'a str,
    pub status: Option<Status>,
    pub stream_name: Option<&'a str>,
    pub limit: u64,
    pub offset: u64,
}

/// One page, most recently seen first, and the count of all rows the filter matches.
pub async fn list(filter: ListFilter<'_>) -> anyhow::Result<(Vec<Issue>, u64)> {
    let client = get_orm_client_rw().await;
    let mut query = issues::Entity::find().filter(issues::Column::OrgId.eq(filter.org_id));
    if let Some(status) = filter.status {
        query = query.filter(issues::Column::Status.eq(status.as_str()));
    }
    if let Some(stream_name) = filter.stream_name {
        query = query.filter(issues::Column::StreamName.eq(stream_name));
    }
    let total = query.clone().count(client).await?;
    let rows = query
        .order_by_desc(issues::Column::LastSeen)
        .order_by_asc(issues::Column::Id)
        .limit(filter.limit)
        .offset(filter.offset)
        .all(client)
        .await?;
    Ok((rows.into_iter().map(to_issue).collect(), total))
}

pub async fn scanned_until(org_id: &str, stream_name: &str) -> anyhow::Result<Option<i64>> {
    let row = scans::Entity::find_by_id((org_id.to_string(), stream_name.to_string()))
        .one(get_orm_client_rw().await)
        .await?;
    Ok(row.map(|row| row.scanned_until))
}

pub async fn set_scanned_until(org_id: &str, stream_name: &str, until: i64) -> anyhow::Result<()> {
    let row = scans::ActiveModel {
        org_id: Set(org_id.to_string()),
        stream_name: Set(stream_name.to_string()),
        scanned_until: Set(until),
    };
    scans::Entity::insert(row)
        .on_conflict(
            OnConflict::columns([scans::Column::OrgId, scans::Column::StreamName])
                .update_column(scans::Column::ScannedUntil)
                .to_owned(),
        )
        .exec(get_orm_client_rw().await)
        .await?;
    Ok(())
}

/// An organization's notification settings; the defaults when it never saved any.
pub async fn notification_settings(org_id: &str) -> anyhow::Result<Settings> {
    let row = notify_settings::Entity::find_by_id(org_id.to_string())
        .one(get_orm_client_rw().await)
        .await?;
    Ok(row
        .and_then(|row| serde_json::from_str(&row.settings).ok())
        .unwrap_or_default())
}

pub async fn set_notification_settings(
    org_id: &str,
    settings: &Settings,
    user: &str,
    now: i64,
) -> anyhow::Result<()> {
    let row = notify_settings::ActiveModel {
        org_id: Set(org_id.to_string()),
        settings: Set(serde_json::to_string(settings)?),
        updated_at: Set(now),
        updated_by: Set(user.to_string()),
    };
    notify_settings::Entity::insert(row)
        .on_conflict(
            OnConflict::column(notify_settings::Column::OrgId)
                .update_columns([
                    notify_settings::Column::Settings,
                    notify_settings::Column::UpdatedAt,
                    notify_settings::Column::UpdatedBy,
                ])
                .to_owned(),
        )
        .exec(get_orm_client_rw().await)
        .await?;
    Ok(())
}

fn to_pending_row(pending: &Pending) -> anyhow::Result<notifications::ActiveModel> {
    Ok(notifications::ActiveModel {
        id: Set(pending.id.clone()),
        org_id: Set(pending.org_id.clone()),
        stream_name: Set(pending.stream_name.clone()),
        issue_id: Set(pending.issue_id.clone()),
        event: Set(pending.event.as_str().to_string()),
        omitted: Set(pending.omitted),
        destinations: Set(serde_json::to_string(&pending.destinations)?),
        attempts: Set(pending.attempts),
        next_attempt_at: Set(pending.next_attempt_at),
        created_at: Set(pending.created_at),
    })
}

pub async fn insert_pending(pending: &Pending) -> anyhow::Result<()> {
    to_pending_row(pending)?
        .insert(get_orm_client_rw().await)
        .await?;
    Ok(())
}

pub async fn update_pending(pending: &Pending) -> anyhow::Result<()> {
    to_pending_row(pending)?
        .update(get_orm_client_rw().await)
        .await?;
    Ok(())
}

pub async fn delete_pending(id: &str) -> anyhow::Result<()> {
    notifications::Entity::delete_by_id(id.to_string())
        .exec(get_orm_client_rw().await)
        .await?;
    Ok(())
}

/// The messages whose next try is due, oldest first.
pub async fn due_pending(now: i64, limit: u64) -> anyhow::Result<Vec<Pending>> {
    let rows = notifications::Entity::find()
        .filter(notifications::Column::NextAttemptAt.lte(now))
        .order_by_asc(notifications::Column::CreatedAt)
        .order_by_asc(notifications::Column::Id)
        .limit(limit)
        .all(get_orm_client_rw().await)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| Pending {
            id: row.id,
            org_id: row.org_id,
            stream_name: row.stream_name,
            issue_id: row.issue_id,
            // An event this build does not know is told as a new issue rather than dropped.
            event: Event::parse(&row.event).unwrap_or(Event::New),
            omitted: row.omitted,
            destinations: serde_json::from_str(&row.destinations).unwrap_or_default(),
            attempts: row.attempts,
            next_attempt_at: row.next_attempt_at,
            created_at: row.created_at,
        })
        .collect())
}
