use serde::{Deserialize, Serialize};

use crate::rules::Rule;
use crate::types::{
    Account, Category, Draft, DraftAttachment, GmailLabel, GmailLabelType, Mail, MailAttachment,
    MailDirection, MailHandled, MailHandledBy, MailImage, MailMailbox, OutboxRecord, OutboxState,
    OutboxStatus, Provider, SendPayload,
};
use crate::workspace::{
    AgentAction, AgentPayload, AgentProposal, AgentProposalPayload, AgentProposalStatus,
    CalendarEvent, CalendarEventSource, CalendarPerson, CalendarResponse, Commitment,
    CommitmentChange, CommitmentStatus, Project, ProjectDecision, ReadFilter, RecentRecipient,
    RecentRecipientKind, RelevanceFilter, SavedContact, SavedContactKind, SavedView,
    SavedViewDefinition, SavedViewKind, SavedViewSort, SentCoverage, Unsubscribe, WorkSession,
    WorkSessionStatus, Workspace,
};

pub const DEMO_NOW: i64 = 1_764_000_000_000;
const DAY: i64 = 86_400_000;
const HOUR: i64 = 3_600_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyntheticDataset {
    pub accounts: Vec<Account>,
    pub messages: Vec<Mail>,
    pub labels: Vec<GmailLabel>,
    pub drafts: Vec<Draft>,
    pub outbox: Vec<OutboxRecord>,
    pub workspace: Workspace,
    pub calendar_events: Vec<CalendarEvent>,
    pub contacts: Vec<SavedContact>,
    pub recent_recipients: Vec<RecentRecipient>,
    pub rules: Vec<Rule>,
    pub saved_views: Vec<SavedView>,
}

impl SyntheticDataset {
    /// A rich, deterministic and 100% synthetic dataset. Every person, company
    /// and address uses a fictional name on example.com or example.org.
    pub fn demo() -> Self {
        let accounts = vec![
            Account {
                id: "acct-work".into(),
                email: "alex.morgan@example.com".into(),
                name: Some("Alex Morgan".into()),
                provider: Provider::Gmail,
                error: None,
                sync_failure: None,
                sync_warning: None,
                sync_status: None,
            },
            Account {
                id: "acct-personal".into(),
                email: "alex@example.org".into(),
                name: Some("Alex Morgan".into()),
                provider: Provider::Fastmail,
                error: None,
                sync_failure: None,
                sync_warning: None,
                sync_status: None,
            },
            Account {
                id: "acct-studio".into(),
                email: "studio@example.com".into(),
                name: Some("Morgan Studio".into()),
                provider: Provider::Icloud,
                error: None,
                sync_failure: None,
                sync_warning: None,
                sync_status: None,
            },
        ];
        let labels = vec![
            GmailLabel {
                id: "INBOX".into(),
                account_id: "acct-work".into(),
                name: "Inbox".into(),
                label_type: GmailLabelType::System,
            },
            GmailLabel {
                id: "SENT".into(),
                account_id: "acct-work".into(),
                name: "Sent".into(),
                label_type: GmailLabelType::System,
            },
            GmailLabel {
                id: "CATEGORY_PROMOTIONS".into(),
                account_id: "acct-work".into(),
                name: "Promotions".into(),
                label_type: GmailLabelType::System,
            },
            GmailLabel {
                id: "CATEGORY_SOCIAL".into(),
                account_id: "acct-work".into(),
                name: "Social".into(),
                label_type: GmailLabelType::System,
            },
            GmailLabel {
                id: "CATEGORY_UPDATES".into(),
                account_id: "acct-work".into(),
                name: "Updates".into(),
                label_type: GmailLabelType::System,
            },
            GmailLabel {
                id: "label-clients".into(),
                account_id: "acct-work".into(),
                name: "Clients".into(),
                label_type: GmailLabelType::User,
            },
        ];

        let mut messages = Vec::new();
        let mut push = |mail: Mail| messages.push(mail);

        let mut m1 = base_mail(
            "work-001",
            "acct-work",
            "Maya Chen",
            "maya.chen@example.org",
            "Atlas launch checklist",
            "Can you review the launch checklist before Friday?",
            DEMO_NOW - 2 * HOUR,
        );
        m1.body = "Hi Alex,\n\nCan you review the launch checklist before Friday? The remaining risk is the email migration window.\n\nThanks,\nMaya".into();
        m1.thread_id = Some("thread-atlas".into());
        m1.message_id = Some("<atlas-1@example.org>".into());
        m1.unread = true;
        m1.reason = "Needs a reply".into();
        m1.relevance = 3;
        m1.label_ids = Some(vec!["INBOX".into(), "label-clients".into()]);
        push(m1);

        let mut m2 = base_mail(
            "work-002",
            "acct-work",
            "Alex Morgan",
            "alex.morgan@example.com",
            "Re: Atlas launch checklist",
            "I can review it tomorrow morning.",
            DEMO_NOW - 90 * 60_000,
        );
        m2.direction = Some(MailDirection::Sent);
        m2.sender = "Alex Morgan".into();
        m2.address = "alex.morgan@example.com".into();
        m2.to = "Maya Chen <maya.chen@example.org>".into();
        m2.thread_id = Some("thread-atlas".into());
        m2.message_id = Some("<atlas-2@example.com>".into());
        m2.in_reply_to = Some("<atlas-1@example.org>".into());
        m2.references = Some(vec!["<atlas-1@example.org>".into()]);
        m2.reason = "Potential personal correspondence".into();
        push(m2);

        let mut m3 = base_mail(
            "work-003",
            "acct-work",
            "Maya Chen",
            "maya.chen@example.org",
            "Re: Atlas launch checklist",
            "Perfect, thank you. I added the migration note.",
            DEMO_NOW - HOUR,
        );
        m3.body = "Perfect, thank you. I added the migration note.\n\nOn Tue, Alex Morgan wrote:\n> I can review it tomorrow morning.".into();
        m3.thread_id = Some("thread-atlas".into());
        m3.message_id = Some("<atlas-3@example.org>".into());
        m3.in_reply_to = Some("<atlas-2@example.com>".into());
        m3.references = Some(vec![
            "<atlas-1@example.org>".into(),
            "<atlas-2@example.com>".into(),
        ]);
        m3.unread = true;
        m3.reason = "Needs a reply".into();
        m3.relevance = 3;
        push(m3);

        let mut security = base_mail(
            "personal-001",
            "acct-personal",
            "Example Bank Security",
            "security@example.com",
            "Your verification code",
            "Your verification code is 481203.",
            DEMO_NOW - 30 * 60_000,
        );
        security.unread = true;
        security.reason = "Security alert".into();
        security.relevance = 3;
        push(security);

        let mut support = base_mail(
            "work-004",
            "acct-work",
            "Quartzline Support",
            "support@example.org",
            "Re: support ticket #4821",
            "We reproduced the sync issue and have a workaround.",
            DEMO_NOW - 5 * HOUR,
        );
        support.reason = "Needs a reply".into();
        support.relevance = 3;
        push(support);

        let mut social1 = base_mail(
            "personal-002",
            "acct-personal",
            "Connectly",
            "notifications@example.com",
            "Riley mentioned you",
            "Riley Quinn mentioned you in a comment.",
            DEMO_NOW - 3 * HOUR,
        );
        social1.category = Category::Other;
        social1.relevance = 1;
        social1.reason = "Potential correspondence".into();
        push(social1);

        let mut social2 = base_mail(
            "personal-003",
            "acct-personal",
            "Chatsphere",
            "notifications@example.org",
            "New reply in weekend-planning",
            "Sam replied to your comment in weekend-planning.",
            DEMO_NOW - 7 * HOUR,
        );
        social2.category = Category::Other;
        social2.relevance = 1;
        social2.reason = "Potential correspondence".into();
        push(social2);

        let mut promo1 = base_mail(
            "personal-004",
            "acct-personal",
            "Aurora Outfitters",
            "news@example.com",
            "Early spring sale: 40% off",
            "Save 40% on outerwear for a limited time.",
            DEMO_NOW - 9 * HOUR,
        );
        promo1.category = Category::Other;
        promo1.relevance = 1;
        promo1.reason = "Promotion".into();
        promo1.label_ids = Some(vec!["CATEGORY_PROMOTIONS".into()]);
        promo1.unsubscribe = Some(Unsubscribe::Link {
            url: "https://example.com/unsubscribe/aurora".into(),
        });
        promo1.images = Some(vec![MailImage {
            src: "https://images.example.com/aurora-banner.png".into(),
            alt: "Aurora outerwear banner".into(),
        }]);
        promo1.html = Some(Some(r#"<div style="font-size:16px"><h1>Early spring sale</h1><p>Save <strong>40%</strong> on outerwear.</p><img src="https://images.example.com/aurora-banner.png" alt="Aurora outerwear banner"></div>"#.into()));
        push(promo1);

        let mut promo2 = base_mail(
            "studio-001",
            "acct-studio",
            "Paper Plane Supply",
            "deals@example.org",
            "Coupon inside: studio paper",
            "Your exclusive coupon expires Sunday.",
            DEMO_NOW - DAY,
        );
        promo2.category = Category::Other;
        promo2.relevance = 1;
        promo2.reason = "Promotion".into();
        push(promo2);

        let mut news1 = base_mail(
            "personal-005",
            "acct-personal",
            "Systems Weekly",
            "writer@example.org",
            "Systems Weekly #42",
            "This week in reliable systems: queues, backpressure and small tools.",
            DEMO_NOW - 2 * DAY,
        );
        news1.category = Category::Other;
        news1.relevance = 1;
        news1.reason = "Newsletter".into();
        news1.unsubscribe = Some(Unsubscribe::Post {
            url: "https://example.com/newsletters/systems/unsubscribe".into(),
        });
        news1.html = Some(Some(r#"<div><h1>Systems Weekly #42</h1><p>This week in reliable systems.</p><blockquote>Backpressure is a feature.</blockquote><pre><code>while queue.full() { wait(); }</code></pre></div>"#.into()));
        news1.images = Some(vec![MailImage {
            src: "https://images.example.com/systems-weekly.png".into(),
            alt: "Systems Weekly diagram".into(),
        }]);
        push(news1);

        let mut news2 = base_mail(
            "work-005",
            "acct-work",
            "Design Digest",
            "digest@example.com",
            "Design Digest: calm interfaces",
            "A weekly roundup of compact interface ideas.",
            DEMO_NOW - 2 * DAY - HOUR,
        );
        news2.category = Category::Other;
        news2.relevance = 1;
        news2.reason = "Newsletter".into();
        push(news2);

        let mut receipt = base_mail(
            "work-006",
            "acct-work",
            "Cirrus Cloud",
            "receipts@example.com",
            "Receipt for invoice INV-1042",
            "Your payment of $42.00 was received.",
            DEMO_NOW - 3 * DAY,
        );
        receipt.category = Category::Other;
        receipt.relevance = 2;
        receipt.reason = "Receipt".into();
        receipt.attachments = Some(vec![MailAttachment {
            id: "att-invoice".into(),
            filename: "INV-1042.pdf".into(),
            content_type: "application/pdf".into(),
            size: 84_120,
            unavailable: None,
            content_id: None,
            upload_id: None,
            source_index: Some(0),
            remote_part: Some("2".into()),
            size_is_estimate: None,
            content: None,
        }]);
        push(receipt);

        let mut shipping = base_mail(
            "personal-006",
            "acct-personal",
            "Parcel Example",
            "orders@example.org",
            "Your order shipped",
            "Order #82931 shipped and arrives Thursday.",
            DEMO_NOW - 4 * DAY,
        );
        shipping.category = Category::Other;
        shipping.relevance = 2;
        shipping.reason = "Receipt".into();
        push(shipping);

        let mut ci = base_mail(
            "work-007",
            "acct-work",
            "Forge CI",
            "notifications@example.com",
            "Build update: emc2-rs passed",
            "Job test-suite passed in 4 minutes.",
            DEMO_NOW - 6 * HOUR,
        );
        ci.category = Category::Other;
        ci.relevance = 2;
        ci.reason = "Notification".into();
        ci.body = "Build update: emc2-rs passed\n\n```rust\n#[test]\nfn syncs_mail() {\n    assert!(syncs());\n}\n```".into();
        ci.preview = "Job test-suite passed in 4 minutes.".into();
        push(ci);

        let mut update = base_mail(
            "studio-002",
            "acct-studio",
            "Studio Calendar",
            "alerts@example.com",
            "Room booking update",
            "The studio room booking has changed to 2 PM.",
            DEMO_NOW - 8 * HOUR,
        );
        update.category = Category::Other;
        update.relevance = 2;
        update.reason = "Notification".into();
        push(update);

        let mut sent_proposal = base_mail(
            "work-008",
            "acct-work",
            "Alex Morgan",
            "alex.morgan@example.com",
            "Atlas migration proposal",
            "Here is the migration proposal you asked for.",
            DEMO_NOW - 2 * DAY,
        );
        sent_proposal.direction = Some(MailDirection::Sent);
        sent_proposal.sender = "Alex Morgan".into();
        sent_proposal.address = "alex.morgan@example.com".into();
        sent_proposal.to = "Maya Chen <maya.chen@example.org>".into();
        sent_proposal.thread_id = Some("thread-proposal".into());
        sent_proposal.message_id = Some("<proposal-1@example.com>".into());
        sent_proposal.body = "Hi Maya,\n\nHere is the migration proposal you asked for. The first milestone is a read-only shadow sync.\n\nBest,\nAlex".into();
        push(sent_proposal);

        let mut sent_personal = base_mail(
            "personal-007",
            "acct-personal",
            "Alex Morgan",
            "alex@example.org",
            "Dinner on Saturday?",
            "Are you still free for dinner on Saturday?",
            DEMO_NOW - DAY - 2 * HOUR,
        );
        sent_personal.direction = Some(MailDirection::Sent);
        sent_personal.sender = "Alex Morgan".into();
        sent_personal.address = "alex@example.org".into();
        sent_personal.to = "Riley Quinn <riley@example.com>".into();
        push(sent_personal);

        let mut archived = base_mail(
            "personal-008",
            "acct-personal",
            "Municipal Example",
            "billing@example.org",
            "Water utility statement is ready",
            "Your statement is ready.",
            DEMO_NOW - 12 * DAY,
        );
        archived.archived = true;
        archived.category = Category::Other;
        archived.relevance = 2;
        archived.reason = "Receipt".into();
        push(archived);

        let mut snoozed = base_mail(
            "work-009",
            "acct-work",
            "Product Newsletter",
            "news@example.org",
            "Product newsletter: winter edition",
            "A digest of product updates.",
            DEMO_NOW - 5 * DAY,
        );
        snoozed.snoozed_until = Some(DEMO_NOW + 2 * DAY);
        snoozed.category = Category::Other;
        snoozed.relevance = 1;
        snoozed.reason = "Newsletter".into();
        push(snoozed);

        let mut handled = base_mail(
            "work-010",
            "acct-work",
            "Facilities Example",
            "alerts@example.org",
            "Desk pass reminder",
            "Remember to bring your desk pass tomorrow.",
            DEMO_NOW - 6 * DAY,
        );
        handled.handled = Some(MailHandled {
            at: DEMO_NOW - DAY,
            by: MailHandledBy::You,
            agent_id: None,
            agent_name: None,
            reason: Some("No action needed".into()),
        });
        handled.category = Category::Other;
        handled.relevance = 1;
        handled.reason = "Notification".into();
        push(handled);

        let mut trash = base_mail(
            "personal-009",
            "acct-personal",
            "Expired Offers",
            "noreply@example.com",
            "Expired coupon",
            "This coupon has expired.",
            DEMO_NOW - 20 * DAY,
        );
        trash.mailbox = Some(MailMailbox {
            path: "Trash".into(),
            uid_validity: "synthetic".into(),
            uid: 991,
        });
        trash.category = Category::Other;
        trash.relevance = 1;
        trash.reason = "Promotion".into();
        push(trash);

        let mut meeting = base_mail(
            "work-011",
            "acct-work",
            "Priya Nair",
            "priya.nair@example.org",
            "Invitation: Atlas review",
            "Invitation: Atlas review, Thursday 2 PM.",
            DEMO_NOW - 4 * HOUR,
        );
        meeting.reason = "Scheduling".into();
        meeting.relevance = 3;
        meeting.unread = true;
        push(meeting);

        let mut receipt_archive = base_mail(
            "studio-003",
            "acct-studio",
            "Frame Shop",
            "receipts@example.org",
            "Invoice paid: framing order",
            "Invoice paid for framing order FS-88.",
            DEMO_NOW - 9 * DAY,
        );
        receipt_archive.archived = true;
        receipt_archive.category = Category::Other;
        receipt_archive.relevance = 2;
        receipt_archive.reason = "Receipt".into();
        push(receipt_archive);

        let commitments = vec![
            commitment(
                "com-overdue",
                "acct-work",
                "work-001",
                "Review Atlas launch checklist",
                CommitmentStatus::NeedsWork,
                Some(DEMO_NOW - DAY),
                None,
                Some("proj-atlas"),
                1,
            ),
            commitment(
                "com-today",
                "acct-work",
                "work-011",
                "Prepare questions for Atlas review",
                CommitmentStatus::NeedsWork,
                Some(DEMO_NOW + 2 * HOUR),
                None,
                Some("proj-atlas"),
                1,
            ),
            commitment(
                "com-upcoming",
                "acct-work",
                "work-008",
                "Confirm migration window",
                CommitmentStatus::NeedsReply,
                Some(DEMO_NOW + 4 * DAY),
                None,
                Some("proj-atlas"),
                1,
            ),
            commitment(
                "com-undated",
                "acct-personal",
                "personal-007",
                "Plan Saturday dinner",
                CommitmentStatus::NeedsReply,
                None,
                None,
                Some("proj-personal"),
                1,
            ),
            commitment(
                "com-waiting",
                "acct-studio",
                "studio-002",
                "Waiting for studio room confirmation",
                CommitmentStatus::Waiting,
                None,
                Some(DEMO_NOW + DAY),
                Some("proj-studio"),
                2,
            ),
            commitment(
                "com-done",
                "acct-work",
                "work-006",
                "File invoice INV-1042",
                CommitmentStatus::Done,
                Some(DEMO_NOW - 2 * DAY),
                None,
                Some("proj-atlas"),
                3,
            ),
        ];

        let projects = vec![
            Project {
                id: "proj-atlas".into(),
                name: "Atlas launch".into(),
                source_mail_ids: vec!["work-001".into(), "work-008".into()],
                account_ids: vec!["acct-work".into()],
                cross_account_confirmed: false,
                revision: 4,
                updated_at: DEMO_NOW - HOUR,
            },
            Project {
                id: "proj-personal".into(),
                name: "Personal plans".into(),
                source_mail_ids: vec!["personal-007".into()],
                account_ids: vec!["acct-personal".into()],
                cross_account_confirmed: false,
                revision: 1,
                updated_at: DEMO_NOW - DAY,
            },
            Project {
                id: "proj-studio".into(),
                name: "Studio operations".into(),
                source_mail_ids: vec!["studio-002".into(), "studio-003".into()],
                account_ids: vec!["acct-studio".into()],
                cross_account_confirmed: false,
                revision: 2,
                updated_at: DEMO_NOW - 2 * DAY,
            },
        ];
        let decisions = vec![
            ProjectDecision {
                id: "dec-1".into(),
                project_id: "proj-atlas".into(),
                text: "Use a read-only shadow sync before migration.".into(),
                source_mail_ids: vec!["work-008".into()],
                created_at: DEMO_NOW - 2 * DAY,
            },
            ProjectDecision {
                id: "dec-2".into(),
                project_id: "proj-atlas".into(),
                text: "Keep Friday as the launch decision deadline.".into(),
                source_mail_ids: vec!["work-001".into()],
                created_at: DEMO_NOW - DAY,
            },
            ProjectDecision {
                id: "dec-3".into(),
                project_id: "proj-studio".into(),
                text: "Book the larger studio room for client reviews.".into(),
                source_mail_ids: vec!["studio-002".into()],
                created_at: DEMO_NOW - 8 * HOUR,
            },
        ];
        let coverage = vec![
            SentCoverage {
                account_id: "acct-work".into(),
                count: 120,
                bound: 500,
                observed_at: DEMO_NOW - HOUR,
                truncated: false,
                earliest: Some(DEMO_NOW - 90 * DAY),
                error: None,
            },
            SentCoverage {
                account_id: "acct-personal".into(),
                count: 64,
                bound: 500,
                observed_at: DEMO_NOW - HOUR,
                truncated: false,
                earliest: Some(DEMO_NOW - 120 * DAY),
                error: None,
            },
        ];
        let proposals = vec![
            agent_proposal(
                "prop-1",
                "agent-assistant",
                "acct-work",
                AgentAction::Draft,
                "work-001",
                AgentProposalStatus::Pending,
            ),
            agent_proposal(
                "prop-2",
                "agent-assistant",
                "acct-work",
                AgentAction::Archive,
                "work-010",
                AgentProposalStatus::Succeeded,
            ),
            agent_proposal(
                "prop-3",
                "agent-assistant",
                "acct-personal",
                AgentAction::Send,
                "personal-007",
                AgentProposalStatus::Failed,
            ),
        ];
        let workspace = Workspace {
            commitments,
            projects,
            decisions,
            coverage,
            proposals,
        };

        let calendar_events = vec![
            calendar_event(
                "cal-1",
                "Atlas review",
                DEMO_NOW + DAY + 14 * HOUR / 60,
                60,
                Some("proj-atlas"),
                false,
            ),
            calendar_event(
                "cal-2",
                "Migration window",
                DEMO_NOW + 4 * DAY,
                120,
                None,
                false,
            ),
            calendar_event(
                "cal-3",
                "Dinner with Riley",
                DEMO_NOW + 2 * DAY,
                90,
                None,
                false,
            ),
            calendar_event(
                "cal-4",
                "Studio client review",
                DEMO_NOW + 3 * DAY,
                60,
                None,
                false,
            ),
            calendar_event(
                "cal-5",
                "Focus: launch checklist",
                DEMO_NOW + 4 * HOUR,
                90,
                Some("com-today"),
                true,
            ),
            calendar_event(
                "cal-6",
                "Focus: room confirmation",
                DEMO_NOW + 2 * DAY + HOUR,
                45,
                Some("com-waiting"),
                true,
            ),
        ];

        let contacts = vec![
            contact("ct-1", "acct-work", "Maya Chen", "maya.chen@example.org"),
            contact("ct-2", "acct-work", "Priya Nair", "priya.nair@example.org"),
            contact(
                "ct-3",
                "acct-work",
                "Quartzline Support",
                "support@example.org",
            ),
            contact("ct-4", "acct-personal", "Riley Quinn", "riley@example.com"),
            contact("ct-5", "acct-personal", "Sam Rivera", "sam@example.org"),
            contact("ct-6", "acct-studio", "Frame Shop", "receipts@example.org"),
            contact("ct-7", "acct-studio", "Jordan Lee", "jordan@example.com"),
            contact("ct-8", "acct-personal", "Casey Patel", "casey@example.org"),
        ];
        let recent_recipients = vec![
            RecentRecipient {
                kind: RecentRecipientKind::Recent,
                id: "rr-1".into(),
                account_id: "acct-work".into(),
                email: "maya.chen@example.org".into(),
                last_sent_at: DEMO_NOW - HOUR,
            },
            RecentRecipient {
                kind: RecentRecipientKind::Recent,
                id: "rr-2".into(),
                account_id: "acct-personal".into(),
                email: "riley@example.com".into(),
                last_sent_at: DEMO_NOW - DAY,
            },
        ];

        let rules = vec![
            Rule {
                id: "rule-maya".into(),
                created_at: Some(DEMO_NOW - 30 * DAY),
                excluded_mail_ids: None,
                account_id: Some("acct-work".into()),
                condition: None,
                sender: "maya.chen@example.org".into(),
                instruction: "Atlas client mail is important".into(),
                category: Category::Important,
                relevance: 3,
                tab: Some(crate::inbox_tabs::InboxTab::Primary),
                agent_id: None,
            },
            Rule {
                id: "rule-ci".into(),
                created_at: Some(DEMO_NOW - 20 * DAY),
                excluded_mail_ids: None,
                account_id: Some("acct-work".into()),
                condition: None,
                sender: "notifications@example.com".into(),
                instruction: "CI mail is an update".into(),
                category: Category::Other,
                relevance: 2,
                tab: Some(crate::inbox_tabs::InboxTab::Updates),
                agent_id: Some("agent-assistant".into()),
            },
            Rule {
                id: "rule-news".into(),
                created_at: Some(DEMO_NOW - 10 * DAY),
                excluded_mail_ids: None,
                account_id: Some("acct-personal".into()),
                condition: None,
                sender: "writer@example.org".into(),
                instruction: "Read newsletters later".into(),
                category: Category::Other,
                relevance: 1,
                tab: Some(crate::inbox_tabs::InboxTab::Newsletters),
                agent_id: None,
            },
            Rule {
                id: "rule-receipts".into(),
                created_at: Some(DEMO_NOW - 8 * DAY),
                excluded_mail_ids: None,
                account_id: Some("acct-work".into()),
                condition: None,
                sender: "receipts@example.com".into(),
                instruction: "Receipts are transactions".into(),
                category: Category::Other,
                relevance: 2,
                tab: Some(crate::inbox_tabs::InboxTab::Transactions),
                agent_id: None,
            },
        ];

        let saved_views = vec![
            saved_view(
                "view-important",
                "Important replies",
                SavedViewKind::Inbox,
                crate::inbox_tabs::InboxTab::Primary,
                "is:unread",
                RelevanceFilter::Three,
            ),
            saved_view(
                "view-receipts",
                "Receipts",
                SavedViewKind::All,
                crate::inbox_tabs::InboxTab::Transactions,
                "",
                RelevanceFilter::All,
            ),
            saved_view(
                "view-newsletters",
                "Read later",
                SavedViewKind::Inbox,
                crate::inbox_tabs::InboxTab::Newsletters,
                "is:unread",
                RelevanceFilter::All,
            ),
        ];

        let drafts = vec![
            draft(
                "draft-1",
                "acct-work",
                vec!["maya.chen@example.org"],
                "Re: Atlas launch checklist",
                "I reviewed the checklist. The migration window looks workable if we keep the rollback note.",
                2,
                false,
            ),
            draft(
                "draft-2",
                "acct-personal",
                vec!["riley@example.com"],
                "Re: Dinner on Saturday?",
                "Yes — does 7 PM work?",
                1,
                false,
            ),
            draft(
                "draft-3",
                "acct-studio",
                vec!["jordan@example.com"],
                "Studio booking follow-up",
                "Could you confirm whether the larger room is available Thursday?",
                1,
                false,
            ),
        ];

        let outbox = vec![
            outbox_record(
                "out-1",
                &drafts[0],
                OutboxState::Pending,
                Some(DEMO_NOW + HOUR),
                false,
            ),
            outbox_record(
                "out-2",
                &drafts[2],
                OutboxState::Pending,
                Some(DEMO_NOW + 3 * HOUR),
                true,
            ),
        ];

        Self {
            accounts,
            messages,
            labels,
            drafts,
            outbox,
            workspace,
            calendar_events,
            contacts,
            recent_recipients,
            rules,
            saved_views,
        }
    }
}

fn base_mail(
    id: &str,
    account_id: &str,
    sender: &str,
    address: &str,
    subject: &str,
    preview: &str,
    date: i64,
) -> Mail {
    Mail::new(
        id,
        account_id,
        format!("remote-{id}"),
        sender,
        address,
        "Alex Morgan <alex.morgan@example.com>",
        subject,
        preview,
        preview,
        date,
    )
}

#[allow(clippy::too_many_arguments)]
fn commitment(
    id: &str,
    account_id: &str,
    source: &str,
    text: &str,
    status: CommitmentStatus,
    due_at: Option<i64>,
    follow_up_at: Option<i64>,
    project_id: Option<&str>,
    revision: u32,
) -> Commitment {
    let due_date = due_at.and_then(|at| {
        chrono::DateTime::from_timestamp_millis(at).map(|date| date.format("%Y-%m-%d").to_string())
    });
    Commitment {
        id: id.into(),
        account_id: account_id.into(),
        source_mail_id: source.into(),
        text: text.into(),
        reason: "Synthetic project evidence".into(),
        status,
        due_at,
        due_date: due_date.clone(),
        follow_up_at,
        evidence_mail_ids: vec![source.into()],
        project_id: project_id.map(str::to_string),
        revision,
        updated_at: DEMO_NOW - HOUR,
        history: vec![CommitmentChange {
            at: DEMO_NOW - DAY,
            status,
            due_at,
            due_date,
            follow_up_at,
            reason: "Created from synthetic mail".into(),
            text: text.into(),
            evidence_mail_ids: vec![source.into()],
        }],
        source_unavailable: None,
    }
}

fn agent_payload(account_id: &str) -> AgentPayload {
    AgentPayload {
        account_id: account_id.into(),
        html: None,
        invitation: None,
        cc: None,
        bcc: None,
        attachments: None,
        to: vec!["maya.chen@example.org".into()],
        subject: "Synthetic follow-up".into(),
        body: "This is a synthetic proposed reply.".into(),
        in_reply_to: None,
        thread_id: None,
        references: None,
        send_unknown: None,
    }
}

fn agent_proposal(
    id: &str,
    agent_id: &str,
    account_id: &str,
    action: AgentAction,
    source: &str,
    status: AgentProposalStatus,
) -> AgentProposal {
    let payload = if matches!(action, AgentAction::Archive | AgentAction::Read) {
        AgentProposalPayload::Mail {
            mail_id: source.into(),
        }
    } else {
        AgentProposalPayload::Draft(Box::new(agent_payload(account_id)))
    };
    AgentProposal {
        id: id.into(),
        agent_id: agent_id.into(),
        account_id: account_id.into(),
        action,
        payload,
        source_mail_id: Some(source.into()),
        source_fingerprint: Some("synthetic-fingerprint".into()),
        source_changed: Some(false),
        origin: Some("app".into()),
        digest: crate::types::sha256_hex(id.as_bytes()),
        created_at: DEMO_NOW - 2 * HOUR,
        status,
        receipt: None,
    }
}

fn calendar_event(
    id: &str,
    title: &str,
    start_ms: i64,
    minutes: i64,
    commitment_id: Option<&str>,
    work_session: bool,
) -> CalendarEvent {
    let start = chrono::DateTime::from_timestamp_millis(start_ms)
        .unwrap_or_default()
        .to_rfc3339();
    let end = chrono::DateTime::from_timestamp_millis(start_ms + minutes * 60_000)
        .unwrap_or_default()
        .to_rfc3339();
    CalendarEvent {
        id: id.into(),
        source: CalendarEventSource::Local,
        title: title.into(),
        start,
        end,
        all_day: false,
        account_id: None,
        location: Some("Example Studio, Room 2".into()),
        description: Some("Synthetic calendar event".into()),
        meet_link: Some("https://meet.example.com/synthetic".into()),
        attendees: vec![
            CalendarPerson {
                email: "alex.morgan@example.com".into(),
                name: Some("Alex Morgan".into()),
                response: Some(CalendarResponse::Accepted),
                self_person: Some(true),
                organizer: Some(true),
            },
            CalendarPerson {
                email: "maya.chen@example.org".into(),
                name: Some("Maya Chen".into()),
                response: Some(CalendarResponse::Tentative),
                self_person: None,
                organizer: None,
            },
        ],
        source_mail_id: None,
        remote_id: None,
        calendar_id: Some("local".into()),
        calendar_name: Some("Local".into()),
        color: Some("slate".into()),
        html_link: None,
        my_response: Some(CalendarResponse::Accepted),
        uid: Some(format!("{id}@example.com")),
        sequence: Some(0),
        organizer: Some("alex.morgan@example.com".into()),
        cancelled: None,
        revision: 1,
        updated_at: DEMO_NOW - HOUR,
        work_session: if work_session {
            commitment_id.map(|commitment| WorkSession {
                commitment_id: commitment.into(),
                busy: true,
                status: WorkSessionStatus::Planned,
                creation_input: format!("Synthetic focus block for {title}"),
            })
        } else {
            None
        },
    }
}

fn contact(id: &str, account_id: &str, name: &str, email: &str) -> SavedContact {
    SavedContact {
        kind: SavedContactKind::Saved,
        id: id.into(),
        account_id: account_id.into(),
        name: name.into(),
        email: email.into(),
        updated_at: DEMO_NOW - 10 * DAY,
    }
}

fn saved_view(
    id: &str,
    name: &str,
    view: SavedViewKind,
    tab: crate::inbox_tabs::InboxTab,
    query: &str,
    relevance: RelevanceFilter,
) -> SavedView {
    SavedView {
        id: id.into(),
        name: name.into(),
        revision: 1,
        definition: SavedViewDefinition {
            view,
            tab,
            query: query.into(),
            account_filter: String::new(),
            label_filter: String::new(),
            read_filter: if query.contains("unread") {
                ReadFilter::Unread
            } else {
                ReadFilter::All
            },
            relevance_filter: relevance,
            sort: SavedViewSort::Newest,
        },
    }
}

fn draft(
    id: &str,
    account_id: &str,
    to: Vec<&str>,
    subject: &str,
    body: &str,
    revision: u32,
    send_unknown: bool,
) -> Draft {
    Draft {
        calendar_context: None,
        id: id.into(),
        account_id: account_id.into(),
        revision,
        updated_at: DEMO_NOW - 30 * 60_000,
        send_unknown,
        html: None,
        invitation: None,
        cc: None,
        bcc: None,
        attachments: Some(vec![DraftAttachment::Inline {
            filename: "notes.txt".into(),
            content_type: "text/plain".into(),
            content: "U3ludGhldGljIG5vdGVz".into(),
        }]),
        to: to.into_iter().map(str::to_string).collect(),
        subject: subject.into(),
        body: body.into(),
        in_reply_to: None,
        thread_id: None,
        references: None,
    }
}

fn send_payload(draft: &Draft) -> SendPayload {
    SendPayload {
        account_id: draft.account_id.clone(),
        html: draft.html.clone(),
        invitation: draft.invitation.clone(),
        cc: draft.cc.clone(),
        bcc: draft.bcc.clone(),
        attachments: draft.attachments.clone(),
        to: draft.to.clone(),
        subject: draft.subject.clone(),
        body: draft.body.clone(),
        in_reply_to: draft.in_reply_to.clone(),
        thread_id: draft.thread_id.clone(),
        references: draft.references.clone(),
        send_unknown: Some(draft.send_unknown),
    }
}

fn outbox_record(
    id: &str,
    draft: &Draft,
    state: OutboxState,
    scheduled_for: Option<i64>,
    review: bool,
) -> OutboxRecord {
    OutboxRecord {
        status: OutboxStatus {
            id: id.into(),
            account_id: draft.account_id.clone(),
            source_draft_id: draft.id.clone(),
            source_revision: draft.revision,
            state,
            created_at: DEMO_NOW - HOUR,
            updated_at: DEMO_NOW - 30 * 60_000,
            due_at: scheduled_for.unwrap_or(DEMO_NOW),
            scheduled_for,
            review,
            warning: review.then(|| "Held for review before sending.".into()),
        },
        payload: send_payload(draft),
        draft: draft.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbox_tabs::{InboxTab, inbox_tab};

    #[test]
    fn demo_dataset_is_rich_and_synthetic() {
        let dataset = SyntheticDataset::demo();
        assert_eq!(dataset.accounts.len(), 3);
        assert!(dataset.messages.len() >= 20);
        assert_eq!(dataset.drafts.len(), 3);
        assert_eq!(dataset.outbox.len(), 2);
        assert_eq!(dataset.workspace.commitments.len(), 6);
        assert_eq!(dataset.workspace.projects.len(), 3);
        assert_eq!(dataset.calendar_events.len(), 6);
        assert_eq!(dataset.contacts.len(), 8);
        assert_eq!(dataset.workspace.proposals.len(), 3);
        assert_eq!(dataset.rules.len(), 4);
        assert_eq!(dataset.saved_views.len(), 3);
        let serialized = serde_json::to_string(&dataset).unwrap();
        for forbidden in [
            "gmail.com\"",
            "fastmail.com\"",
            "icloud.com\"",
            "outlook.com",
            "linkedin.com",
            "discord.com",
            "substack.com",
            "LinkedIn",
            "Discord",
            "Substack",
            "Contoso",
            "Northwind",
        ] {
            assert!(
                !serialized.contains(forbidden),
                "real provider domain leaked: {forbidden}"
            );
        }
    }

    #[test]
    fn demo_messages_cover_inbox_tabs_and_states() {
        let dataset = SyntheticDataset::demo();
        let mut tabs = std::collections::HashSet::new();
        for mail in &dataset.messages {
            tabs.insert(inbox_tab(mail, &dataset.rules));
        }
        for tab in [
            InboxTab::Primary,
            InboxTab::Social,
            InboxTab::Promotions,
            InboxTab::Newsletters,
            InboxTab::Transactions,
            InboxTab::Updates,
        ] {
            assert!(tabs.contains(&tab), "missing {tab:?}");
        }
        assert!(
            dataset
                .messages
                .iter()
                .any(|mail| mail.direction == Some(MailDirection::Sent))
        );
        assert!(dataset.messages.iter().any(|mail| mail.archived));
        assert!(
            dataset
                .messages
                .iter()
                .any(|mail| mail.snoozed_until.is_some())
        );
        assert!(dataset.messages.iter().any(|mail| mail.handled.is_some()));
        assert!(dataset.messages.iter().any(|mail| {
            mail.mailbox
                .as_ref()
                .is_some_and(|mailbox| mailbox.path == "Trash")
        }));
        assert!(
            dataset
                .messages
                .iter()
                .any(|mail| mail.html.as_ref().is_some_and(|html| html
                    .as_ref()
                    .is_some_and(|html| html.contains("<pre><code>"))))
        );
        assert!(dataset.messages.iter().any(|mail| {
            mail.attachments
                .as_ref()
                .is_some_and(|items| !items.is_empty())
        }));
        assert!(
            dataset
                .messages
                .iter()
                .any(|mail| mail.unsubscribe.is_some())
        );
    }

    #[test]
    fn demo_dataset_serializes_as_camel_case_json() {
        let dataset = SyntheticDataset::demo();
        let value = serde_json::to_value(&dataset).unwrap();
        assert!(value["accounts"][0].get("syncFailure").is_none());
        assert!(value["messages"][0].get("accountId").is_some());
        assert!(
            value["workspace"]["commitments"][0]
                .get("sourceMailId")
                .is_some()
        );
        assert!(value["calendarEvents"][0].get("allDay").is_some());
    }
}
