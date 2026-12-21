#pragma once
#define GL_GLEXT_PROTOTYPES
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GL/gl.h>
#include <cairo.h>
#include <openvr.h>
#include <cstring>
#include <vector>

class PanelTexture {
    EGLDisplay display_=EGL_NO_DISPLAY;
    EGLContext context_=EGL_NO_CONTEXT;
    EGLSurface surface_=EGL_NO_SURFACE;
    GLuint texture_=0;
    int width_,height_;
    std::vector<unsigned char> pixels_;
public:
    PanelTexture(int width,int height):width_(width),height_(height),pixels_(width*height*4){}
    ~PanelTexture(){
        if(texture_)glDeleteTextures(1,&texture_);
        if(display_==EGL_NO_DISPLAY)return;
        eglMakeCurrent(display_,EGL_NO_SURFACE,EGL_NO_SURFACE,EGL_NO_CONTEXT);
        if(surface_!=EGL_NO_SURFACE)eglDestroySurface(display_,surface_);
        if(context_!=EGL_NO_CONTEXT)eglDestroyContext(display_,context_);
        eglTerminate(display_);
    }
    bool initialize(){
        auto getPlatform=reinterpret_cast<PFNEGLGETPLATFORMDISPLAYEXTPROC>(eglGetProcAddress("eglGetPlatformDisplayEXT"));
        if(getPlatform)display_=getPlatform(EGL_PLATFORM_SURFACELESS_MESA,EGL_DEFAULT_DISPLAY,nullptr);
        if(display_==EGL_NO_DISPLAY||!eglInitialize(display_,nullptr,nullptr)){
            display_=eglGetDisplay(EGL_DEFAULT_DISPLAY);
            if(display_==EGL_NO_DISPLAY||!eglInitialize(display_,nullptr,nullptr))return false;
        }
        if(!eglBindAPI(EGL_OPENGL_API))return false;
        EGLConfig config{};
        EGLint count=0;
        const EGLint attrs[]{EGL_SURFACE_TYPE,EGL_PBUFFER_BIT,EGL_RENDERABLE_TYPE,EGL_OPENGL_BIT,EGL_NONE};
        if(!eglChooseConfig(display_,attrs,&config,1,&count)||!count)return false;
        const EGLint size[]{EGL_WIDTH,1,EGL_HEIGHT,1,EGL_NONE};
        surface_=eglCreatePbufferSurface(display_,config,size);
        context_=eglCreateContext(display_,config,EGL_NO_CONTEXT,nullptr);
        if(surface_==EGL_NO_SURFACE||context_==EGL_NO_CONTEXT||
           !eglMakeCurrent(display_,surface_,surface_,context_))return false;
        glGenTextures(1,&texture_);
        glBindTexture(GL_TEXTURE_2D,texture_);
        glTexParameteri(GL_TEXTURE_2D,GL_TEXTURE_MIN_FILTER,GL_LINEAR);
        glTexParameteri(GL_TEXTURE_2D,GL_TEXTURE_MAG_FILTER,GL_LINEAR);
        glTexImage2D(GL_TEXTURE_2D,0,GL_RGBA8,width_,height_,0,GL_BGRA,GL_UNSIGNED_BYTE,nullptr);
        return texture_&&glGetError()==GL_NO_ERROR;
    }
    bool update(cairo_surface_t* frame,bool metersOnly=false,bool quick=false){
        cairo_surface_flush(frame);
        const auto* source=cairo_image_surface_get_data(frame);
        const auto stride=cairo_image_surface_get_stride(frame);
        glBindTexture(GL_TEXTURE_2D,texture_);
        auto upload=[&](int x,int y,int w,int h){
            for(int row=0;row<h;++row)
                std::memcpy(pixels_.data()+(h-1-row)*w*4,source+(y+row)*stride+x*4,w*4);
            glTexSubImage2D(GL_TEXTURE_2D,0,x,height_-y-h,w,h,GL_BGRA,GL_UNSIGNED_BYTE,pixels_.data());
        };
        if(metersOnly&&quick&&width_==1200)upload(26,527,1148,330);
        else if(metersOnly&&width_==1200&&height_>=1040){
            for(int side=0;side<2;++side){
                const int x=16+side*590;
                upload(x+112,111,463,35);
                for(int j=0;j<5;++j)upload(x+214,161+j*100,358,41);
                for(int j=0;j<4;++j)upload(x+6,245+j*100,110,52);
            }
        }else upload(0,0,width_,height_);
        glFlush();
        return glGetError()==GL_NO_ERROR;
    }
    vr::EVROverlayError submit(vr::IVROverlay& overlay,vr::VROverlayHandle_t panel)const{
        const vr::Texture_t frame{reinterpret_cast<void*>(static_cast<uintptr_t>(texture_)),
                                  vr::TextureType_OpenGL,vr::ColorSpace_Gamma};
        return overlay.SetOverlayTexture(panel,&frame);
    }
};
