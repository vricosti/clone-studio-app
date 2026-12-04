/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://github.com/vricosti/clone-studio-app
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

//! The user's messaging-site descriptors (a process of its own: the user's
//! set is global).

use cs_lang::Lang;
use cs_server::messaging_sites::{all, host_of, parse, set_user, unsupported_named};

/// Only the tried site ships; a user's descriptor under the data root still
/// adds a site, and lifts the refusal for it.
#[test]
fn a_users_descriptor_adds_a_site_and_lifts_the_refusal() {
    assert_eq!(all().len(), 1);
    assert_eq!(host_of(Lang::English, "on Telegram"), None);
    assert!(unsupported_named(Lang::English, "send it on Telegram").is_some());
    let t = include_str!("../messaging-sites/untested/telegram.toml");
    set_user(vec![parse(t).unwrap()]);
    assert_eq!(
        host_of(Lang::English, "on Telegram").as_deref(),
        Some("web.telegram.org")
    );
    assert_eq!(
        unsupported_named(Lang::English, "send it on Telegram"),
        None
    );
    assert_eq!(all().len(), 2);
    set_user(Vec::new());
    // The unverified examples still parse.
    parse(include_str!("../messaging-sites/untested/messenger.toml")).unwrap();
}

/// "Send it on <a service never tried>" is refused in the user's
/// language; the tried site and other requests are not.
#[test]
fn a_send_on_a_service_never_tried_is_refused() {
    use cs_server::workflows::voice_message::send_refusal;
    let (fr, en) = (Lang::French, Lang::English);
    let r = send_refusal(fr, "envoie un vocal à Bob sur Telegram").unwrap();
    assert!(r.contains("Telegram") && r.contains("pas encore"), "{r}");
    let r = send_refusal(en, "send a voice message to Bob on Messenger").unwrap();
    assert!(
        r.contains("Messenger") && r.contains("not supported"),
        "{r}"
    );
    assert_eq!(send_refusal(fr, "envoie un vocal à Bob sur WhatsApp"), None);
    assert_eq!(send_refusal(fr, "envoie un vocal à Bob"), None);
    assert_eq!(send_refusal(en, "what is Telegram?"), None);
}
