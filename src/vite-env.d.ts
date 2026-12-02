/// <reference types="vite/client" />
// 这里是declare先对 TypeScript 的全局类型声明文件，通常用于声明一些全局变量、模块或类型，以便在整个项目中使用。
// 下一步是在ts在其他文件引用vue文件时，能够正确识别.vue文件的类型声明，避免报错。
declare module "*.vue" {
  import type { DefineComponent } from "vue";
  const component: DefineComponent<{}, {}, any>;
  export default component;
}
