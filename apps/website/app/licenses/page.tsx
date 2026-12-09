import fs from "node:fs";
import path from "node:path";
import type { Metadata } from "next";
import { H2, P, PageHeader } from "@/components/prose";

export const metadata: Metadata = {
  title: "라이선스",
  description: "Better POSTECH VPN과 함께 배포되는 오픈소스 구성 요소의 라이선스",
};

function readLicense(file: string) {
  return fs.readFileSync(path.join(process.cwd(), "content", "licenses", file), "utf8").trim();
}

const components = [
  { name: "OpenConnect", license: "LGPL-2.1", note: "VPN 연결 엔진" },
  { name: "Tauri", license: "Apache-2.0 / MIT", note: "데스크톱 앱 프레임워크" },
  { name: "React", license: "MIT", note: "" },
  { name: "Next.js", license: "MIT", note: "이 웹사이트" },
  { name: "Radix UI", license: "MIT", note: "" },
  { name: "Tailwind CSS", license: "MIT", note: "" },
  { name: "Lucide", license: "ISC", note: "아이콘" },
  { name: "Hickory DNS", license: "Apache-2.0 / MIT", note: "" },
];

export default function LicensesPage() {
  const fonts = [
    { name: "Inter", copyright: "Copyright © 2016 The Inter Project Authors", text: readLicense("inter-OFL.txt") },
    {
      name: "Pretendard",
      copyright: "Copyright © 2021 Kil Hyung-jin, with Reserved Font Name Pretendard",
      text: readLicense("pretendard-OFL.txt"),
    },
  ];
  return (
    <article className="container-page max-w-[760px]">
      <PageHeader title="라이선스" description="Better POSTECH VPN의 원본 코드는 Apache License 2.0으로 배포됩니다." />

      <H2>오픈소스 구성 요소</H2>
      <P>앱과 웹사이트는 다음 프로젝트를 사용합니다. 전체 목록과 고지는 앱의 라이선스 화면에서 확인할 수 있습니다.</P>
      <table className="mt-4 w-full border-t border-border text-[13px]">
        <caption className="sr-only">구성 요소와 라이선스</caption>
        <thead className="sr-only">
          <tr>
            <th scope="col">구성 요소</th>
            <th scope="col">라이선스</th>
          </tr>
        </thead>
        <tbody>
          {components.map((c) => (
            <tr key={c.name} className="border-b border-border">
              <th scope="row" className="py-2.5 text-left font-medium">
                {c.name}
                {c.note && <span className="ml-2 font-normal text-muted-foreground">{c.note}</span>}
              </th>
              <td className="py-2.5 text-right whitespace-nowrap text-muted-foreground">{c.license}</td>
            </tr>
          ))}
        </tbody>
      </table>

      <H2>글꼴</H2>
      <P>Inter와 Pretendard는 SIL Open Font License 1.1로 배포되며, 이 사이트와 앱에 함께 포함되어 외부 서버 없이 제공됩니다.</P>
      {fonts.map((f) => (
        <section key={f.name} aria-label={f.name} className="mt-6">
          <h3 className="text-sm font-medium">{f.name}</h3>
          <p className="mt-1 text-[13px] text-muted-foreground">{f.copyright} · SIL Open Font License 1.1</p>
          <details className="mt-2">
            <summary className="cursor-pointer rounded-sm text-[13px] text-accent-text">라이선스 전문 보기</summary>
            <pre className="mt-3 max-h-[360px] overflow-auto rounded-lg border border-border bg-surface p-4 font-mono text-[11.5px] leading-[18px] whitespace-pre-wrap text-muted-foreground">
              {f.text}
            </pre>
          </details>
        </section>
      ))}

      <H2>상표</H2>
      <P>
        POSTECH은 포항공과대학교의 명칭입니다. 이 프로젝트는 학교와 제휴하거나 보증을 받지 않았으며, 학교의 엠블럼이나 워드마크를 사용하지 않습니다. F5와 BIG-IP는 F5, Inc.의 상표입니다.
      </P>
    </article>
  );
}
