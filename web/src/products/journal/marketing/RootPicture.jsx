// The journal's picture on the brand root: three days of the page and an echo beside the last of them, on its own night
// canvas at any hour.

import React from 'react';
import { t } from '../i18n/entry/index.js';
import './journalRootPicture.css';

export function JournalPicture({ stage }) {
  return (
    <div className="jnPicture" data-brand="journal" data-theme="dark" data-stage={stage}>
      <div className="jnPicture-page">
        <p className="jnPicture-day">{t('journal.root.firstDay')}</p>
        <p className="jnPicture-text">{t('journal.root.firstPage')}</p>
        <p className="jnPicture-day">{t('journal.root.secondDay')}</p>
        <p className="jnPicture-text">{t('journal.root.secondPage')}</p>
        <div className="jnPicture-today">
          <p className="jnPicture-day">{t('journal.root.today')}</p>
          <p className="jnPicture-text">{t('journal.root.todayFirst')}</p>
          <p className="jnPicture-text">{t('journal.root.todaySecond')}</p>
          <p className="jnPicture-text">{t('journal.root.todayThird')}</p>
          <div className="jnPicture-echo">
            <p className="jnPicture-day">{t('journal.root.echoDay')}</p>
            <p className="jnPicture-passage">{t('journal.root.echoPassage')}</p>
            <p className="jnPicture-source">{t('journal.root.echoSource')}</p>
          </div>
        </div>
      </div>
    </div>
  );
}
