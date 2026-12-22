// A landing's first HTML, drawn by the landing itself: what a visitor sees before the code runs is what the code draws.

import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { AuthContext } from '../auth/AuthProvider.jsx';
import { DoorContext } from '../auth/SignInDoor.jsx';
import { PRODUCTS } from '../products.js';
import { BrandLanding } from './BrandLanding.jsx';
import { ProductLanding } from './ProductLanding.jsx';

const UNANSWERED_ACCOUNT = { status: 'loading', user: null, signOut() {} };
const SHUT_DOOR = { open() {}, lendHost() {} };

export async function landingFirstHtml(path) {
  const product = PRODUCTS.find((each) => each.landing.href === path);
  const landing = product
    ? <ProductLanding product={product} page={await product.landing.page()} />
    : <BrandLanding />;

  return renderToStaticMarkup(
    <AuthContext.Provider value={UNANSWERED_ACCOUNT}>
      <DoorContext.Provider value={SHUT_DOOR}>
        <div data-first-html={path}>{landing}</div>
      </DoorContext.Provider>
    </AuthContext.Provider>,
  );
}
