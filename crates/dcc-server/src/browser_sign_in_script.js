// Finds and fills a sign-in form (`browser_sign_in.rs`). Runs in the page
// once per call and answers only with what kind of step shows: no value, no
// text of the page. `input` is written in by DCC as JSON.
((input) => {
  try {
    const plain = (value) => String(value || "").normalize("NFD").replace(/[\u0300-\u036f]/g, "")
      .replace(/\s+/g, " ").trim().toLowerCase().slice(0, 400);
    const roots = [document];
    for (let at = 0, seen = 0; at < roots.length && roots.length < 60; at += 1) {
      const walker = document.createTreeWalker(roots[at], NodeFilter.SHOW_ELEMENT);
      let one;
      while (seen < 20000 && (one = walker.nextNode())) {
        seen += 1;
        if (one.shadowRoot) roots.push(one.shadowRoot);
      }
    }
    const all = (selector) => roots.flatMap((root) => Array.from(root.querySelectorAll(selector)));
    // Seen by a person: forms keep hidden password fields for browsers' own
    // password managers, and traps for robots.
    const seen = (element) => {
      const box = element.getBoundingClientRect();
      if (box.width < 4 || box.height < 4 || box.right + window.scrollX <= 0 || box.bottom + window.scrollY <= 0) return false;
      for (let at = element, depth = 0; at && depth < 40; depth += 1) {
        const style = getComputedStyle(at);
        if (style.display === "none" || Number(style.opacity) < 0.05) return false;
        if (at === element && style.visibility !== "visible") return false;
        at = at.parentElement || (at.getRootNode() instanceof ShadowRoot ? at.getRootNode().host : null);
      }
      return true;
    };
    const kind = (field) => (field.getAttribute("type") || "text").toLowerCase();
    const about = (field) => plain([
      field.name, field.id, field.autocomplete, field.getAttribute("aria-label"), field.placeholder,
      ...Array.from(field.labels || []).slice(0, 2).map((label) => label.textContent),
    ].join(" "));
    const fields = all("input").filter((field) => !field.disabled && !field.readOnly
      && ["text", "email", "tel", "number", "password"].includes(kind(field)) && seen(field));
    const boxes = fields.filter((field) => field.maxLength === 1);
    const codeWords = /one-time-code|otp|totp|one.?time|2fa|mfa|two.?factor|verif\w* ?code|authenticat\w* code|(security|access|login|digit) code|codigo (de|do) (verificacao|acesso|seguranca|autentic|app|login|uso)|digitos/;
    const others = /postal|zip|\bcep\b|cupom|coupon|promo|desconto|country|area code|\bddd\b|captcha/;
    const isCode = (field) => {
      const words = about(field);
      return !others.test(words) && (codeWords.test(words)
        || /^(code|codigo|token|pin)$/.test(plain(field.name || field.id)));
    };
    const codes = fields.filter(isCode);
    const secrets = fields.filter((field) => kind(field) === "password" && !codes.includes(field) && !boxes.includes(field));
    const texts = fields.filter((field) => kind(field) !== "password" && !codes.includes(field) && !boxes.includes(field));
    const userWords = /user|e-?mail|login|usuario|\bcpf\b|\bcnpj\b|identifier|identificador|account|conta/;
    const clickable = (scope) => Array.from(scope.querySelectorAll('button, input[type="submit"], input[type="image"], [role="button"]')).filter(seen);
    const named = (button) => plain([button.innerText || button.value, button.getAttribute("aria-label"), button.title].join(" "));
    const goes = /entrar|continuar|acessar|avancar|proxim|confirmar|verificar|validar|enviar|sign ?in|log ?in|log ?on|continue|next|submit|verify|confirm/;
    const elsewhere = /google|facebook|apple|github|microsoft|gitlab|linkedin|passkey|chave de acesso|biometri|mostrar|exibir|ocultar|\bshow\b|\bhide\b|senha\?|esquec|forgot|criar|create|\bsso\b|cadastr|sign ?up|register|voltar|\bback\b|reenviar|resend|sem senha|link/;
    const submitter = (field) => {
      let scope = field.form;
      for (let at = field.parentElement, depth = 0; !scope && at && depth < 8; depth += 1, at = at.parentElement) {
        if (clickable(at).some((button) => goes.test(named(button)) && !elsewhere.test(named(button)))) scope = at;
      }
      if (!scope) return null;
      const buttons = clickable(scope).filter((button) => !elsewhere.test(named(button)));
      return buttons.find((button) => goes.test(named(button)))
        || buttons.find((button) => button.type === "submit") || null;
    };
    const userFor = (secret) => {
      const near = texts.filter((field) => (!secret.form || field.form === secret.form)
        && (field.compareDocumentPosition(secret) & Node.DOCUMENT_POSITION_FOLLOWING));
      return near.filter((field) => userWords.test(about(field)) || kind(field) === "email").pop() || near.pop() || null;
    };
    const alone = () => {
      const page = /sign.?in|log.?in|entrar|acess|auth|conta|account/.test(plain(location.pathname + location.hash))
        || all("h1, h2, h3, legend").some((title) => /entrar|entre |acess|log ?in|sign ?in|bem.vind|welcome/.test(plain(title.textContent)) && seen(title))
        // The one thing the page asks for.
        || texts.length === 1;
      return texts.find((field) => {
        const scope = field.form || field.parentElement;
        const words = plain(scope && scope.innerText);
        if (/newsletter|inscrev|subscri|assinar|novidades/.test(words)) return false;
        if (!(kind(field) === "email" || userWords.test(about(field)))) return false;
        const button = submitter(field);
        return Boolean(button) && (page || /username|webauthn/.test(field.autocomplete || "")
          || /entrar|acessar|sign ?in|log ?in/.test(named(button)));
      }) || null;
    };
    let step = "none";
    let user = null;
    if (secrets.length > 1) step = "other";
    else if (secrets.length === 1) {
      step = secrets[0].autocomplete === "new-password" ? "other" : "password";
      user = userFor(secrets[0]);
    } else if (boxes.length >= 4 || codes.length) step = "code";
    else if ((user = alone())) step = "user";

    const put = (field, text) => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
      field.focus({ preventScroll: true });
      setter.call(field, text);
      field.dispatchEvent(new InputEvent("input", { bubbles: true, composed: true, data: text, inputType: "insertText" }));
      field.dispatchEvent(new Event("change", { bubbles: true, composed: true }));
      return field.value === text;
    };
    const target = step === "password" ? secrets[0] : step === "user" ? user : codes[0] || boxes[0];
    let ok = false;
    // Never on another page than the one DCC just checked.
    const here = location.origin === input.origin && step === input.step;
    if (input.mode === "fill" && here) {
      if (step === "user") ok = put(user, input.login);
      if (step === "password") {
        ok = (!user || put(user, input.login)) && put(secrets[0], input.password);
      }
      if (step === "code") {
        const single = codes.find((field) => field.maxLength !== 1);
        ok = single ? put(single, input.code)
          : boxes.length >= input.code.length && Array.from(input.code).every((digit, index) => put(boxes[index], digit));
      }
    }
    let press = "";
    if (input.mode === "submit" && here && target) {
      const button = submitter(target);
      if (button && (button.disabled || button.getAttribute("aria-disabled") === "true")) press = "wait";
      else if (button) { button.click(); press = "done"; }
      else if (target.form) { target.form.requestSubmit(); press = "done"; }
      else { target.focus({ preventScroll: true }); press = "enter"; }
    }
    if (input.mode === "clean") {
      // A refused form keeps what was typed: a person's eye button, or a
      // picture, would show it.
      for (const field of all("input")) {
        if ((input.password && field.value === input.password) || (input.code && field.value === input.code)) put(field, "");
      }
    }
    const captcha = all("iframe").some((frame) => {
      const box = frame.getBoundingClientRect();
      return /recaptcha|hcaptcha|turnstile|challenges\.cloudflare|arkoselabs/.test(frame.src)
        && box.width >= 200 && box.height >= 60 && seen(frame) && !frame.closest(".grecaptcha-badge");
    });
    const refused = all('[role="alert"], [aria-invalid="true"], [class*="error" i]')
      .some((element) => seen(element) && (element.matches("input") || plain(element.textContent)));
    const page = step !== "code" ? "" : document.body.innerText.slice(0, 6000).normalize("NFD")
      .replace(/[\u0300-\u036f]/g, "").toLowerCase();
    return {
      step, ok, press, captcha, refused,
      origin: location.origin,
      load: performance.timeOrigin,
      ready: document.readyState === "complete",
      byApp: /authenticator|autenticador|authy|two.?factor app/.test(page),
      byMessage: /\bsms\b|text message|mensagem|enviamos|enviado (para|ao)|we.{0,12}(sent|emailed|texted)|check your (e-?mail|phone|inbox)|caixa de entrada/.test(page),
    };
  } catch (_) {
    return { step: "none", ok: false, press: "", captcha: false, refused: false, origin: location.origin, load: 0, ready: false, byApp: false, byMessage: false };
  }
})(__INPUT__)
